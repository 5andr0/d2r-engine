//! D2R_BENCH_GRASS=1 selects a separate schedule in the frame-bench
//! pass collector. Use D2R_BENCH_PASS_TRACE for a fresh JSONL path and
//! D2R_BENCH_PASS_FRAMES for an optional host list. At native 1080p the
//! 1152² placement alone is 202.5 MiB per host. Keep each burst small.
//! The texture rows hash unpadded texels, including the raw (possibly loaded)
//! UV background. The grass_placement row also joins covered pixels to live
//! record content on the collector thread. All byte hashes are SHA-256.
use super::{Frame, Plane};
use crate::map_grass_draw::{LitMode, lit_mode};
use crate::map_grass_placement as pl;
use crate::map_grass::{GrassDomain, frame_grass::FrameGrass};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) const DEFAULT: &str = "398,400,490,491";
const PLACEMENT: &str = "grass_placement";
const COUNTER: usize = pl::COUNTER_WORDS as usize * 4;
const HEADER: usize = COUNTER + pl::ARGS_RESET.len() * 4;
const STRIDE: usize = pl::RECORD_STRIDE as usize;

pub(super) struct Placement {
    pub(super) index: usize,
    pub(super) buffer: wgpu::Buffer,
    capacity: u32,
    mode: LitMode,
}

impl Frame {
    // record_frame has finished the shift and draws. No later window
    // has reused the shared records, t41 or the visibility attachments yet.
    pub(in super::super) fn grass_inputs(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        domain: &GrassDomain,
        frame: &FrameGrass,
    ) {
        let host = frame.host_key();
        let drawn = host.is_some() && !crate::grass_probe::on("nograss");
        let mode = lit_mode();
        let p = frame.bench_placement();
        let capacity = p.plan.capacity;
        // The extra record at index capacity is a sentinel. Never copy it.
        // The live length becomes known only when the counter maps.
        let size = HEADER as u64 + p.plan.record_bytes;
        if !self.reserve(size) {
            self.unavailable(PLACEMENT, "readback budget exceeded");
        } else {
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bench grass counter, indirect args and records"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_buffer_to_buffer(&p.counter, 0, &buffer, 0, COUNTER as u64);
            encoder.copy_buffer_to_buffer(
                &p.args,
                0,
                &buffer,
                COUNTER as u64,
                (HEADER - COUNTER) as u64,
            );
            encoder.copy_buffer_to_buffer(
                &p.records,
                0,
                &buffer,
                HEADER as u64,
                p.plan.record_bytes,
            );
            self.placement = Some(Placement {
                index: self.passes.len(),
                buffer,
                capacity,
                mode,
            });
            self.passes.push(json!({
                "name": PLACEMENT, "capacity": capacity, "stride": STRIDE,
                "host_key": host, "lit_mode": format!("{mode:?}"), "drawn": drawn
            }));
        }
        if let Some(height) = &domain.height {
            self.copy(encoder, "grass_t41", height.texture());
        } else {
            self.unavailable("grass_t41", "no frame height pass");
        }
        if drawn {
            let targets = domain.targets();
            self.copy(encoder, "grass_ids", targets.ids.texture());
            self.copy(encoder, "grass_uv", targets.uv.texture());
        } else {
            self.unavailable("grass_ids", "no frame blade draw");
            self.unavailable("grass_uv", "no frame blade draw");
        }
    }

    pub(in super::super) fn grass_end(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::Texture,
        depth: &wgpu::Texture,
        normal: &wgpu::Texture,
    ) {
        if !self.passes.iter().any(|row| row["name"] == PLACEMENT) {
            for name in [PLACEMENT, "grass_t41", "grass_ids", "grass_uv"] {
                self.unavailable(name, "no frame placement recorded");
            }
        }
        self.copy(encoder, "grass_hdr", hdr);
        self.copy(encoder, "grass_depth", depth);
        self.copy(encoder, "grass_normal", normal);
    }
}

impl Placement {
    pub(super) fn collect(&self, row: &mut Value, mapped: &[bool], planes: &[(usize, Plane)]) {
        if !mapped[self.index] {
            row["unavailable"] = json!("map failed or timed out");
            return;
        }
        let slice = self.buffer.slice(..);
        match slice.get_mapped_range() {
            Err(e) => row["unavailable"] = json!(format!("map range: {e}")),
            Ok(bytes) => match placement(row, self.capacity, &bytes) {
                Err(e) => row["unavailable"] = json!(e),
                Ok(live) => {
                    row["visibility"] = self
                        .visibility(live, mapped, planes)
                        .unwrap_or_else(|e| json!({"unavailable": e}));
                }
            },
        }
        self.buffer.unmap();
    }

    fn visibility(
        &self,
        live: &[u8],
        mapped: &[bool],
        planes: &[(usize, Plane)],
    ) -> Result<Value, &'static str> {
        if self.mode == LitMode::Replay {
            return Err("replay clear aliases live ID zero");
        }
        let plane = |name: &str| {
            planes
                .iter()
                .find(|(i, p)| mapped[*i] && p.name == name)
                .map(|(_, p)| p)
                .ok_or("visibility target unavailable")
        };
        let ids = plane("grass_ids")?;
        let uv = plane("grass_uv")?;
        if ids.bytes_per_texel != 4 || (ids.width, ids.height) != (uv.width, uv.height) {
            return Err("incompatible visibility targets");
        }
        let id_slice = ids.buffer.slice(..);
        let uv_slice = uv.buffer.slice(..);
        let id_data = id_slice.get_mapped_range().map_err(|_| "ID map range")?;
        let uv_data = uv_slice.get_mapped_range().map_err(|_| "UV map range")?;
        visibility(
            live,
            self.capacity,
            [ids.width, ids.height],
            (&id_data, ids.padded_row as usize),
            (
                &uv_data,
                uv.padded_row as usize,
                uv.bytes_per_texel as usize,
            ),
        )
    }
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().expect("four-byte word"))
}

// Preserve the raw header even when its count cannot identify a live prefix.
// Sort references only, retaining duplicates. Neither the draw nor the mapped
// staging bytes are modified.
fn placement<'a>(
    row: &mut Value,
    capacity: u32,
    bytes: &'a [u8],
) -> Result<&'a [u8], &'static str> {
    let Some((header, records)) = bytes.split_at_checked(HEADER) else {
        return Err("short placement header");
    };
    let counter: Vec<_> = header[..COUNTER].chunks_exact(4).map(word).collect();
    let args: Vec<_> = header[COUNTER..].chunks_exact(4).map(word).collect();
    let count = counter[1];
    row["counter"] = json!(counter);
    row["args"] = json!(args);
    if capacity == 0 || capacity > pl::MAX_CAPACITY || records.len() != capacity as usize * STRIDE {
        return Err("invalid placement extent");
    }
    if count > capacity {
        return Err("counter exceeds capacity");
    }
    if count != args[1] {
        return Err("counter and instance count disagree");
    }
    if args[3] != 0 {
        return Err("nonzero first instance");
    }
    let live = &records[..count as usize * STRIDE];
    row["count"] = json!(count);
    row["ordered_sha256"] = json!(format!("{:x}", Sha256::digest(live)));
    let mut sorted: Vec<_> = live.chunks_exact(STRIDE).collect();
    sorted.sort_unstable();
    let mut hash = Sha256::new();
    for record in sorted {
        hash.update(record);
    }
    row["sorted_sha256"] = json!(format!("{:x}", hash.finalize()));
    Ok(live)
}

// Position is the zero-based row-major pixel index, encoded as u64 LE.
// Hash positions alone, and positions followed by record or UV bytes.
// Omit the reserved clear ID entirely, including any inherited UV texels.
fn visibility(
    live: &[u8],
    capacity: u32,
    [width, height]: [u32; 2],
    (ids, id_stride): (&[u8], usize),
    (uv, uv_stride, bpp): (&[u8], usize, usize),
) -> Result<Value, &'static str> {
    let (w, h) = (width as usize, height as usize);
    if w == 0
        || h == 0
        || !matches!(bpp, 2 | 8)
        || w > id_stride / 4
        || w > uv_stride / bpp
        || id_stride.checked_mul(h) != Some(ids.len())
        || uv_stride.checked_mul(h) != Some(uv.len())
    {
        return Err("invalid visibility layout");
    }
    let mut covered = 0u64;
    let mut coverage = Sha256::new();
    let mut winners = Sha256::new();
    let mut coords = Sha256::new();
    for y in 0..h {
        let id_row = &ids[y * id_stride..][..w * 4];
        let uv_row = &uv[y * uv_stride..][..w * bpp];
        for (x, (id, texel)) in id_row
            .chunks_exact(4)
            .zip(uv_row.chunks_exact(bpp))
            .enumerate()
        {
            let id = word(id);
            if id == capacity {
                continue;
            }
            if id as usize >= live.len() / STRIDE {
                return Err("ID outside live placement");
            }
            let pos = ((y * w + x) as u64).to_le_bytes();
            covered += 1;
            coverage.update(pos);
            winners.update(pos);
            winners.update(&live[id as usize * STRIDE..][..STRIDE]);
            coords.update(pos);
            coords.update(texel);
        }
    }
    Ok(json!({
        "covered_pixels": covered,
        "coverage_sha256": format!("{:x}", coverage.finalize()),
        "winner_sha256": format!("{:x}", winners.finalize()),
        "uv_sha256": format!("{:x}", coords.finalize())
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focused_default_fits_pending_budget_even_without_a_drain() {
        let hosts = super::super::selection(DEFAULT).unwrap();
        let row = |bytes: u64| (1920 * bytes).next_multiple_of(256) * 1080;
        // Two HDR/depth/normal triplets, IDs, UV and D16 height. Budget
        // the wider optional formats and the largest permitted placement.
        let textures = 2 * (row(8) + row(4) + row(8)) + row(4) + row(8) + 2048 * 2048 * 2;
        let placement = HEADER as u64 + u64::from(pl::MAX_CAPACITY) * pl::RECORD_STRIDE;
        assert_eq!(hosts.len(), 4);
        assert!((textures + placement) * hosts.len() as u64 <= super::super::MAX_PENDING);
    }

    fn sample(count: u32, args_count: u32, records: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; HEADER];
        bytes[4..8].copy_from_slice(&count.to_le_bytes());
        let mut args = pl::ARGS_RESET;
        args[1] = args_count;
        for (dst, arg) in bytes[COUNTER..].chunks_exact_mut(4).zip(args) {
            dst.copy_from_slice(&arg.to_le_bytes());
        }
        for &value in records {
            bytes.extend_from_slice(&[value; STRIDE]);
        }
        bytes
    }

    fn summary(records: &[u8]) -> Value {
        let mut row = json!({});
        let bytes = sample(3, 3, records);
        let live = placement(&mut row, records.len() as u32, &bytes).unwrap();
        assert_eq!(live.len(), 3 * STRIDE);
        row
    }

    #[test]
    fn order_changes_only_order_hash_and_duplicate_counts_matter() {
        let a = summary(&[7, 3, 7, 99]);
        let b = summary(&[3, 7, 7, 77]);
        assert_eq!(a, summary(&[7, 3, 7, 11]));
        assert_ne!(a["ordered_sha256"], b["ordered_sha256"]);
        assert_eq!(a["sorted_sha256"], b["ordered_sha256"]);
        assert_eq!(a["sorted_sha256"], b["sorted_sha256"]);
        assert_ne!(a["sorted_sha256"], summary(&[7, 3, 3, 99])["sorted_sha256"]);
        assert_eq!(a["counter"], json!([0, 3, 0, 0, 0, 0, 0, 0]));
        assert_eq!(a["args"], json!([11, 3, 0, 0]));
    }

    #[test]
    fn zero_and_full_counts_and_malformed_placement() {
        let mut row = json!({});
        assert!(
            placement(&mut row, 1, &sample(0, 0, &[17]))
                .unwrap()
                .is_empty()
        );
        assert_eq!(row["ordered_sha256"], d2r_shader::sha256(b""));
        assert_eq!(row["ordered_sha256"], row["sorted_sha256"]);
        assert_eq!(
            placement(&mut row, 1, &sample(1, 1, &[5])).unwrap(),
            &[5; STRIDE]
        );
        let mut offset = sample(1, 1, &[1]);
        offset[HEADER - 4] = 1;
        for bad in [
            vec![0; HEADER - 1],
            sample(1, 1, &[]),
            sample(0, 0, &[0, 0]),
            sample(2, 2, &[1]),
            sample(1, 0, &[1]),
            offset,
        ] {
            let mut row = json!({});
            assert!(placement(&mut row, 1, &bad).is_err());
            assert!(row.get("ordered_sha256").is_none());
            assert!(row.get("sorted_sha256").is_none());
        }
    }

    #[test]
    fn visibility_joins_live_content_and_ignores_loaded_background_and_padding() {
        let check = |values: [u8; 2], ids: [u32; 6], uv: [u8; 12]| {
            let records = sample(2, 2, &values);
            let ids: Vec<_> = ids.into_iter().flat_map(u32::to_le_bytes).collect();
            visibility(&records[HEADER..], 3, [2, 2], (&ids, 12), (&uv, 6, 2))
        };
        let uv = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let ids = [0, 3, 99, 3, 1, 99];
        let a = check([7, 8], ids, uv).unwrap();
        assert_eq!(a["covered_pixels"], 2);
        let b = check(
            [8, 7],
            [1, 3, 44, 3, 0, 44],
            [1, 2, 0, 0, 0, 0, 0, 0, 9, 10, 0, 0],
        )
        .unwrap();
        assert_eq!(a, b);
        let c = check([8, 7], ids, uv).unwrap();
        assert_ne!(a["winner_sha256"], c["winner_sha256"]);
        assert_eq!(a["coverage_sha256"], c["coverage_sha256"]);
        assert_eq!(a["uv_sha256"], c["uv_sha256"]);
        let d = check([7, 8], ids, [0; 12]).unwrap();
        assert_ne!(a["uv_sha256"], d["uv_sha256"]);
        assert_eq!(a["winner_sha256"], d["winner_sha256"]);
        let moved = check([7, 8], [0, 3, 99, 1, 3, 99], uv).unwrap();
        assert_eq!(a["covered_pixels"], moved["covered_pixels"]);
        assert_ne!(a["coverage_sha256"], moved["coverage_sha256"]);
        for bad in [2, 4, u32::MAX] {
            assert!(check([7, 8], [0, 3, 99, 3, bad, 99], uv).is_err());
        }
        assert!(visibility(&[], 3, [1, 1], (&[0; 3], 4), (&[0; 2], 2, 2)).is_err());
    }
}
