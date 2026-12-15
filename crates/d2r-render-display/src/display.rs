//! Accepted source-display CPU recipe: the original 13-draw bloom schedule, the LUT_COMBINE1
//! constant block, the installed 65^3 grading volume payload and the adapter capability admission
//! that the raw-wgpu map display chain (`map_display`) binds. No device creation here.
//! The Bevy image/mesh assets, the retained Rock/Water/actor display fixtures and
//! the offscreen command were removed with Bevy; the grading DDS is read directly (legacy header,
//! D3DFMT 113 = RGBA16F, payload at byte 128, both hashes pinned as before).
use crate::{Result, actor_materials::sha, need};
use serde::Serialize;
use wgpu::TextureUsages;

pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;
pub const LUT_BYTES: usize = 65 * 65 * 65 * 8;
pub const GRADING_PATH: &str =
    "artifacts/synchronous-chain/display03/source/data/hd/env/lut/default.dds";
const GRADING_SHA: &str = "5de1685618099a57b5e1e6ccb31618eb03f98587f8086faf42b10c2ad9dd5507";
const GRADING_PAYLOAD_SHA: &str =
    "f9679f82e6e16df797fb542dbe78e13b5f5f4f2ecc2f56374534573b75236947";

const BLOOM_CB_SHA: &str = "4dcdf1818829ad227bd5aeee725ebe9afc6879bd9f5dab933af1cc7be5d16522";
pub const MISSING_PROGRAM: &str = "Unsupported original display: reviewed complete display10 shader package (including original Apply2) is unavailable";
const SIZES: [(u32, u32); 8] = [
    (1920, 1080),
    (1920, 1080),
    (960, 540),
    (480, 270),
    (240, 135),
    (120, 67),
    (60, 33),
    (30, 16),
];
/// 923: the bloom pyramid of an output extent: level 0 (input) and level 1
/// (cutoff target) at the extent, then six integer halvings (`>> 1`). At
/// 1920x1080 this is exactly the retained bloom-render12 schedule [`SIZES`].
/// Original allocation (STATIC): six levels
/// floor(W/2^(i+1)) x floor(H/2^(i+1)), i = 0..5, no minimum-size clamp; the
/// cutoff scratch and destination at the full source size. So the
/// 13-draw schedule is resolution independent (wiki "4K render path923").
pub fn bloom_sizes(extent: (u32, u32)) -> [(u32, u32); 8] {
    let mut s = [extent; 8];
    for i in 2..8 {
        s[i] = (s[i - 1].0 >> 1, s[i - 1].1 >> 1);
    }
    s
}


fn bad(s: impl Into<String>) -> crate::Error {
    crate::Error::Invalid(s.into())
}
/// Validates any installed original 65x65x65 single-level RGBA16F (D3DFMT 113) legacy-header DDS
/// grading volume (such as `default.dds`, `characterCreate_1.characterCreate.dds`, or
/// `ui_lobby.dds`) and returns its `LUT_BYTES` texel payload starting at byte 128.
pub fn grading_volume_image(bytes: &[u8]) -> Result<Vec<u8>> {
    const DDSD_DEPTH: u32 = 0x80_0000;
    const DDPF_FOURCC: u32 = 0x4;
    const DDSCAPS2_VOLUME: u32 = 0x20_0000;
    need(bytes.len() == 128 + LUT_BYTES && &bytes[..4] == b"DDS ", "Original grading DDS legacy header")?;
    let u = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    need(u(4) == 124 && u(76) == 32, "Original grading DDS legacy header")?;
    need(
        u(8) & DDSD_DEPTH != 0 && u(12) == 65 && u(16) == 65 && u(24) == 65 && u(28) <= 1 && u(112) & DDSCAPS2_VOLUME != 0,
        "Original grading DDS 65x65x65 single-level volume",
    )?;
    need(u(80) & DDPF_FOURCC != 0 && u(84) == 113, "Original grading DDS RGBA16F (D3DFMT 113)")?;
    Ok(bytes[128..].to_vec())
}

/// The hash-bound original grading volume: `default.dds`, a legacy-header DDS (no DX10 block) of a
/// 65x65x65 volume with one level in D3DFMT 113 (A16B16G16R16F, the wgpu `Rgba16Float` layout).
/// Returns the texel payload (bytes 128.., `LUT_BYTES` long). Both the file and the payload SHA-256
/// are pinned, as the retired Bevy DDS admission did; any other file is refused.
pub fn grading_image(bytes: &[u8]) -> Result<Vec<u8>> {
    need(
        sha(bytes) == GRADING_SHA,
        "Original grading DDS identity differs",
    )?;
    let data = grading_volume_image(bytes)?;
    need(
        data.len() == LUT_BYTES && sha(&data) == GRADING_PAYLOAD_SHA,
        "Original grading 65-cube payload bytes differ",
    )?;
    Ok(data)
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub enum BloomProgram {
    Cutoff0,
    Downsample1,
    Apply2,
}
#[derive(Clone, Debug, Serialize)]
pub struct BloomDraw {
    pub source: usize,
    pub destination: usize,
    pub program: BloomProgram,
    pub weight_bits: u32,
    pub viewport: (u32, u32),
    /// All32 source bytes; the remainder of the256B view is nonconsumed padding.
    pub source_cb32: [u8; 32],
}
#[derive(Clone, Debug, Serialize)]
pub struct SourceDisplayPlan {
    pub bloom: Vec<BloomDraw>,
    /// 923: output extent of the schedule (receipts keep the native shape).
    #[serde(skip)]
    pub extent: (u32, u32),
}
impl SourceDisplayPlan {
    pub fn original(base: &[u8]) -> Result<Self> {
        Self::original_at(base, (WIDTH, HEIGHT))
    }
    /// 923: the retained schedule at an output extent: every per-draw
    /// reciprocal is `1/size(source)` of [`bloom_sizes`] (the same rewrite of
    /// the retained base words [16..24] the native schedule applies).
    ///
    /// Words 0..3 are game data (the visual profile's bloomCutoff,
    /// bloomIntensity, bloomSoftness, bloomSoftnessMultiplier). A base whose
    /// words differ from the Act I capture (`BLOOM_CB_SHA`) loads with one
    /// `VERSION WARN:` line ([`bloom_base_warning`]); the runtime never refuses
    /// a game data value. The program structure (32 bytes, finite data words,
    /// word 6 = the program literal 0.0015625, word 7 = 0) is still required.
    pub fn original_at(base: &[u8], extent: (u32, u32)) -> Result<Self> {
        need(extent.0 >= 64 && extent.1 >= 64 && extent.0 <= 8192 && extent.1 <= 8192, "bloom output extent")?;
        let sizes = bloom_sizes(extent);
        need(base.len() == 32, "Original bloom base CB is 32 bytes")?;
        let word = |i: usize| u32::from_le_bytes(base[i * 4..i * 4 + 4].try_into().unwrap());
        need(
            (0..4).all(|i| f32::from_bits(word(i)).is_finite()) && word(6) == 0x3acccccd && word(7) == 0,
            "Original bloom base CB structure (finite data words, program literal word 6, word 7 = 0) differs",
        )?;
        if let Some(w) = bloom_base_warning(base) {
            let mut seen = BLOOM_WARNINGS.lock().unwrap_or_else(|e| e.into_inner());
            if !seen.contains(&w) {
                eprintln!("{w}");
                seen.push(w);
            }
        }
        let pairs = [
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 4),
            (4, 5),
            (5, 6),
            (6, 7),
            (7, 6),
            (6, 5),
            (5, 4),
            (4, 3),
            (3, 2),
            (2, 0),
        ];
        let mut bloom = Vec::new();
        for (index, (source, destination)) in pairs.into_iter().enumerate() {
            let mut cb: [u8; 32] = base.try_into().unwrap();
            cb[16..20].copy_from_slice(&(1f32 / sizes[source].0 as f32).to_le_bytes());
            cb[20..24].copy_from_slice(&(1f32 / sizes[source].1 as f32).to_le_bytes());
            bloom.push(BloomDraw {
                source,
                destination,
                program: if index == 0 {
                    BloomProgram::Cutoff0
                } else if index < 7 {
                    BloomProgram::Downsample1
                } else {
                    BloomProgram::Apply2
                },
                weight_bits: if index == 12 {
                    0.2f32.to_bits()
                } else {
                    1f32.to_bits()
                },
                viewport: sizes[destination],
                source_cb32: cb,
            });
        }
        let plan = Self { bloom, extent };
        plan.validate()?;
        Ok(plan)
    }
    /// Public recipe fields are always re-admitted before asset creation/use.
    pub fn validate(&self) -> Result<()> {
        let pairs = [
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 4),
            (4, 5),
            (5, 6),
            (6, 7),
            (7, 6),
            (6, 5),
            (5, 4),
            (4, 3),
            (3, 2),
            (2, 0),
        ];
        need(
            self.bloom.len() == 13,
            "Original bloom requires exactly13 draws",
        )?;
        let sizes = bloom_sizes(self.extent);
        need(self.extent != (WIDTH, HEIGHT) || sizes == SIZES, "923 pyramid formula reproduces the retained native schedule")?;
        // Words 0..3 are the profile bloom fields (game data): every draw carries
        // the same finite words; their values are not pinned here (see `original_at`).
        let data: [f32; 4] = std::array::from_fn(|i| f32::from_le_bytes(self.bloom[0].source_cb32[i * 4..i * 4 + 4].try_into().unwrap()));
        need(data.iter().all(|v| v.is_finite()), "Original bloom data words are finite")?;
        for (index, (draw, (source, destination))) in self.bloom.iter().zip(pairs).enumerate() {
            need(
                draw.source == source
                    && draw.destination == destination
                    && source != destination
                    && draw.viewport == sizes[destination]
                    && draw.weight_bits
                        == if index == 12 {
                            0.2f32.to_bits()
                        } else {
                            1f32.to_bits()
                        }
                    && draw.program
                        == if index == 0 {
                            BloomProgram::Cutoff0
                        } else if index < 7 {
                            BloomProgram::Downsample1
                        } else {
                            BloomProgram::Apply2
                        },
                "Original bloom source/destination/format-class/weight/order differs",
            )?;
            let expected = [
                data[0],
                data[1],
                data[2],
                data[3],
                1f32 / sizes[source].0 as f32,
                1f32 / sizes[source].1 as f32,
                f32::from_bits(0x3acccccd),
                0.,
            ];
            need(
                draw.source_cb32.as_slice() == bytemuck::cast_slice::<f32, u8>(&expected),
                "Original bloom32B source CB/reciprocal differs",
            )?;
        }
        Ok(())
    }
    pub fn require_complete_programs(&self) -> Result<()> {
        self.validate()?;
        Err(bad(MISSING_PROGRAM))
    }
}
/// `VERSION WARN:` line when a bloom base's data words (0..3, the visual
/// profile's bloom fields) differ from the Act I capture the CPU tests were
/// proven on (None when equal).
pub fn bloom_base_warning(base: &[u8]) -> Option<String> {
    let found = sha(base);
    (found != BLOOM_CB_SHA).then(|| {
        let words: Vec<f32> = base.chunks_exact(4).take(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        format!("VERSION WARN: bloom base words {words:?} differ from the Act I capture (sha256 {BLOOM_CB_SHA}, found {found}); the schedule uses them (CPU tests were proven on the capture)")
    })
}
static BLOOM_WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// Every bloom `VERSION WARN:` line emitted by this process, in emission order.
pub fn bloom_warnings() -> Vec<String> {
    BLOOM_WARNINGS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
/// Exact retained host reconstruction, not a native final-upload readback oracle.
pub fn lut_constants() -> Result<Vec<u8>> {
    let mut words = [0f32; 320];
    for i in [140, 145, 150, 189] {
        words[i] = 1.;
    }
    words[199] =
        ((1.055f64 * 0.0031308f64.powf(1.0 / 2.4000000953674316) - 0.055) / 0.0031308) as f32;
    need(
        words[199].to_bits() == 0x414eb84b,
        "Source-host LUT knee expression differs from pinned CPU evaluation",
    )?;
    words[203] = 80.;
    words[208] = 250.;
    words[209] = 0.01;
    words[210] = 2.4;
    words[264..268].copy_from_slice(&[1., 125., 1., -0.5]);
    words[268..272].copy_from_slice(&[0.0001, 0.0001, 0.77, 0.9]);
    Ok(words.into_iter().flat_map(f32::to_le_bytes).collect())
}
/// Pure capability admission: inputs must be the actual selected adapter/device,
/// not inferred from compilation. No adapter is selected by this function.
pub fn validate_capabilities(
    features: wgpu::Features,
    limits: &wgpu::Limits,
    r11: wgpu::TextureFormatFeatures,
    rgba16: wgpu::TextureFormatFeatures,
    rgba8: wgpu::TextureFormatFeatures,
) -> Result<()> {
    need(
        features.contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE),
        "Unsupported native R11G11B10 render feature",
    )?;
    need(
        limits.max_compute_invocations_per_workgroup >= 512
            && limits.max_compute_workgroup_size_x >= 8
            && limits.max_compute_workgroup_size_y >= 8
            && limits.max_compute_workgroup_size_z >= 8
            && limits.max_compute_workgroups_per_dimension >= 9
            && limits.max_texture_dimension_3d >= 65
            && limits.max_texture_dimension_2d >= WIDTH
            && limits.max_uniform_buffer_binding_size >= 1280
            && limits.max_bind_groups >= 3
            && limits.max_storage_textures_per_shader_stage >= 1,
        "Unsupported original8-cube compute/resource limits; no retile",
    )?;
    let render =
        TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
    let flags =
        wgpu::TextureFormatFeatureFlags::FILTERABLE | wgpu::TextureFormatFeatureFlags::BLENDABLE;
    need(
        r11.allowed_usages.contains(render) && r11.flags.contains(flags),
        "Unsupported native R11 format usages/filter/blend",
    )?;
    need(
        rgba16
            .allowed_usages
            .contains(render | TextureUsages::COPY_DST | TextureUsages::STORAGE_BINDING)
            && rgba16
                .flags
                .contains(flags | wgpu::TextureFormatFeatureFlags::STORAGE_WRITE_ONLY),
        "Unsupported native RGBA16F image/storage/filter/blend",
    )?;
    need(
        rgba8
            .allowed_usages
            .contains(TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC),
        "Unsupported source RGBA8UNORM output",
    )
}
/// Explicit RGB presentation only. Retain the original RGBA file independently.
pub fn presentation_rgb(raw_rgba: &[u8]) -> Result<Vec<u8>> {
    need(
        raw_rgba.len() == WIDTH as usize * HEIGHT as usize * 4,
        "Tonemap raw RGBA8 size differs",
    )?;
    Ok(raw_rgba
        .chunks_exact(4)
        .flat_map(|p| p[..3].iter().copied())
        .collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::TextureFormat;
    fn base() -> Vec<u8> {
        [
            0x3f800000u32,
            0x3f800000,
            0,
            0x3f800000,
            0x3a088889,
            0x3a72b9d6,
            0x3acccccd,
            0,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect()
    }
    /// 923: the pyramid formula reproduces the retained native schedule
    /// byte for byte; 4K halves from 3840x2160 with the same 13 draws.
    #[test]
    fn pyramid_native_identity_and_uhd_sizes() {
        assert_eq!(bloom_sizes((WIDTH, HEIGHT)), SIZES);
        let a = SourceDisplayPlan::original(&base()).unwrap();
        let b = SourceDisplayPlan::original_at(&base(), (WIDTH, HEIGHT)).unwrap();
        assert_eq!(serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&b).unwrap());
        assert!(a.bloom.iter().zip(&b.bloom).all(|(x, y)| x.source_cb32 == y.source_cb32 && x.viewport == y.viewport));
        let u = SourceDisplayPlan::original_at(&base(), (3840, 2160)).unwrap();
        assert_eq!(bloom_sizes((3840, 2160)), [(3840, 2160), (3840, 2160), (1920, 1080), (960, 540), (480, 270), (240, 135), (120, 67), (60, 33)]);
        assert_eq!(u.bloom[0].source_cb32[16..24], [(1f32 / 3840.).to_le_bytes(), (1f32 / 2160.).to_le_bytes()].concat()[..]);
        assert_eq!(u.bloom.len(), 13);
        u.validate().unwrap();
        let mut bad = u.clone();
        bad.extent = (WIDTH, HEIGHT);
        assert!(bad.validate().is_err());
    }
    #[test]
    fn source_schedule_rejects_order_alias_weight_reciprocal_and_tail_changes() {
        let original = SourceDisplayPlan::original(&base()).unwrap();
        assert!(
            original
                .require_complete_programs()
                .unwrap_err()
                .to_string()
                .contains("Unsupported original display")
        );
        let mut bads = Vec::new();
        let mut p = original.clone();
        p.bloom.pop();
        bads.push(p);
        let mut p = original.clone();
        p.bloom.swap(1, 2);
        bads.push(p);
        let mut p = original.clone();
        p.bloom[0].source = 1;
        bads.push(p);
        let mut p = original.clone();
        p.bloom[12].weight_bits = 1f32.to_bits();
        bads.push(p);
        let mut p = original.clone();
        p.bloom[4].viewport.1 += 1;
        bads.push(p);
        let mut p = original.clone();
        p.bloom[7].program = BloomProgram::Downsample1;
        bads.push(p);
        let mut p = original.clone();
        p.bloom[1].source_cb32[16..20].copy_from_slice(&(1f32 / 960.).to_le_bytes());
        bads.push(p);
        let mut p = original.clone();
        p.bloom[0].source_cb32[24..28].fill(0);
        bads.push(p);
        let mut p = original.clone();
        p.bloom[0].source_cb32[28..32].copy_from_slice(&1f32.to_le_bytes());
        bads.push(p);
        let mut p = original.clone();
        p.bloom[5].source_cb32[0..4].copy_from_slice(&0.5f32.to_le_bytes());
        bads.push(p);
        for p in bads {
            assert!(p.validate().is_err());
        }
        let mut b = base();
        b[24] ^= 1;
        assert!(SourceDisplayPlan::original(&b).is_err());
        let mut b = base();
        b[0..4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(SourceDisplayPlan::original(&b).is_err());
        assert!(SourceDisplayPlan::original(&[]).is_err());
    }
    /// Other profile bloom fields (game data) load and warn once; the
    /// schedule carries them in words 0..3 of every draw. The Act I base does not warn.
    #[test]
    fn changed_bloom_fields_load_and_warn() {
        assert_eq!(bloom_base_warning(&base()), None);
        let mut b = base();
        for (i, v) in [0.75f32, 1.5, 0.25, 2.].iter().enumerate() {
            b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        let plan = SourceDisplayPlan::original_at(&b, (3840, 2160)).expect("other bloom fields must load");
        plan.validate().unwrap();
        assert!(plan.bloom.iter().all(|d| d.source_cb32[..16] == b[..16]));
        SourceDisplayPlan::original(&b).unwrap();
        let w = bloom_warnings();
        let lines: Vec<_> = w.iter().filter(|l| l.contains("[0.75, 1.5, 0.25, 2.0]")).collect();
        assert_eq!(lines.len(), 1, "{w:?}");
        assert!(lines[0].starts_with("VERSION WARN: bloom base words") && lines[0].contains(BLOOM_CB_SHA) && lines[0].contains(&sha(&b)));
    }
    fn capabilities() -> (
        wgpu::Features,
        wgpu::Limits,
        [wgpu::TextureFormatFeatures; 3],
    ) {
        let features = wgpu::Features::RG11B10UFLOAT_RENDERABLE;
        let limits = wgpu::Limits {
            max_compute_invocations_per_workgroup: 512,
            ..Default::default()
        };
        let formats = [
            TextureFormat::Rg11b10Ufloat,
            TextureFormat::Rgba16Float,
            TextureFormat::Rgba8Unorm,
        ]
        .map(|f| f.guaranteed_format_features(features));
        (features, limits, formats)
    }
    #[test]
    fn capability_negatives_do_not_retile_or_replace_native_formats() {
        let (f, l, a) = capabilities();
        validate_capabilities(f, &l, a[0], a[1], a[2]).unwrap(); // Synthetic table only, no adapter proof.
        assert!(validate_capabilities(wgpu::Features::empty(), &l, a[0], a[1], a[2]).is_err());
        let mut low = l.clone();
        low.max_compute_invocations_per_workgroup = 256;
        assert!(validate_capabilities(f, &low, a[0], a[1], a[2]).is_err());
        for which in 0..6 {
            let mut low = l.clone();
            match which {
                0 => low.max_texture_dimension_3d = 64,
                1 => low.max_compute_workgroup_size_z = 4,
                2 => low.max_compute_workgroups_per_dimension = 8,
                3 => low.max_uniform_buffer_binding_size = 1024,
                4 => low.max_bind_groups = 2,
                _ => low.max_storage_textures_per_shader_stage = 0,
            }
            assert!(validate_capabilities(f, &low, a[0], a[1], a[2]).is_err());
        }
        let mut b = a;
        b[0].flags
            .remove(wgpu::TextureFormatFeatureFlags::BLENDABLE);
        assert!(validate_capabilities(f, &l, b[0], b[1], b[2]).is_err());
        let mut b = a;
        b[0].flags
            .remove(wgpu::TextureFormatFeatureFlags::FILTERABLE);
        assert!(validate_capabilities(f, &l, b[0], b[1], b[2]).is_err());
        let mut b = a;
        b[1].allowed_usages.remove(TextureUsages::STORAGE_BINDING);
        assert!(validate_capabilities(f, &l, b[0], b[1], b[2]).is_err());
        let mut b = a;
        b[2].allowed_usages.remove(TextureUsages::COPY_SRC);
        assert!(validate_capabilities(f, &l, b[0], b[1], b[2]).is_err());
    }
    #[test]
    fn full_constant_views_preserve_known_words_and_padding_qualification() {
        let cb = lut_constants().unwrap();
        assert_eq!(cb.len(), 1280);
        let word = |i: usize| u32::from_le_bytes(cb[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(word(199), 0x414eb84b);
        assert_eq!(word(140), 1f32.to_bits());
        assert_eq!(word(203), 80f32.to_bits());
        assert_eq!(word(271), 0.9f32.to_bits());
        assert!(cb[1088..].iter().all(|b| *b == 0));
        assert!(grading_image(&[]).is_err());
    }
    #[test]
    fn presentation_preserves_rgb_and_does_not_modify_raw_alpha_or_apply_transfer() {
        let raw = [9, 128, 240, 0].repeat(WIDTH as usize * HEIGHT as usize);
        let saved = raw.clone();
        let rgb = presentation_rgb(&raw).unwrap();
        assert_eq!(&rgb[..3], &[9, 128, 240]);
        assert_eq!(raw, saved);
        assert_eq!(rgb.len(), WIDTH as usize * HEIGHT as usize * 3);
        assert!(presentation_rgb(&raw[..raw.len() - 1]).is_err());
    }
    #[test]
    fn grading_volume_image_validates_structure_for_non_default_luts() {
        let mut dds = vec![0u8; 128 + LUT_BYTES];
        dds[..4].copy_from_slice(b"DDS ");
        let put = |buf: &mut [u8], off: usize, v: u32| buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut dds, 4, 124);
        put(&mut dds, 8, 0x80_0000);
        put(&mut dds, 12, 65);
        put(&mut dds, 16, 65);
        put(&mut dds, 24, 65);
        put(&mut dds, 28, 1);
        put(&mut dds, 76, 32);
        put(&mut dds, 80, 0x4);
        put(&mut dds, 84, 113);
        put(&mut dds, 112, 0x20_0000);
        dds[128] = 0x5a;
        let payload = grading_volume_image(&dds).expect("valid 65^3 RGBA16F volume");
        assert_eq!(payload.len(), LUT_BYTES);
        assert_eq!(payload[0], 0x5a);
        // Hash-pinned default.dds loader still rejects non-default volumes.
        assert!(grading_image(&dds).is_err());
        // Mutated header fields fail closed.
        let mut wrong_dim = dds.clone();
        put(&mut wrong_dim, 12, 33);
        assert!(grading_volume_image(&wrong_dim).is_err());
        let mut wrong_fmt = dds.clone();
        put(&mut wrong_fmt, 84, 116);
        assert!(grading_volume_image(&wrong_fmt).is_err());
        assert!(grading_volume_image(&dds[..dds.len() - 8]).is_err());
    }
    #[test]
    #[ignore = "Requires the retained original grading DDS (D2R_RENDER_WORKSPACE); CPU only"]
    fn grading_dds_payload_and_fail_closed_mutations() {
        let root = std::env::var("D2R_RENDER_WORKSPACE").expect("Explicit source workspace");
        let bytes = std::fs::read(std::path::Path::new(&root).join(GRADING_PATH)).unwrap();
        let data = grading_image(&bytes).unwrap();
        assert_eq!(&data[..], &bytes[128..]); // Independent retained DDS payload oracle.
        let mut altered = bytes.clone();
        altered[128] ^= 1;
        assert!(grading_image(&altered).is_err());
    }
}
