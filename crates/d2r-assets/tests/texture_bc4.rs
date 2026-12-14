use d2r_assets::texture::{Format, SourceViewFormat, read_texture};

fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn fixture(tag: u32, width: u32, height: u32, levels: u32, block_bytes: usize) -> Vec<u8> {
    let mut bytes = vec![0; 36 + levels as usize * 8];
    put(&mut bytes, 0, 0x2845443c);
    put(&mut bytes, 4, tag);
    put(&mut bytes, 8, width);
    put(&mut bytes, 12, height);
    put(&mut bytes, 28, levels);
    for mip in 0..levels {
        let w = (width >> mip).max(1);
        let h = (height >> mip).max(1);
        let length = w.div_ceil(4) as usize * h.div_ceil(4) as usize * block_bytes;
        let at = 36 + mip as usize * 8;
        let offset = bytes.len();
        put(&mut bytes, at, length as u32);
        put(&mut bytes, at + 4, (offset - at - 4) as u32);
        bytes.extend((0..length).map(|i| (i as u8).wrapping_add(mip as u8)));
    }
    bytes
}

#[test]
fn bc4_preserves_full_mips_and_exact_single_channel_view() {
    let source = fixture(63, 5, 7, 3, 8);
    let texture = read_texture(&source).unwrap();
    assert_eq!(texture.source_format, 63);
    assert_eq!(texture.format, Format::Bc4);
    assert_eq!(texture.format.block_dimensions(), (4, 4));
    assert_eq!(texture.format.block_bytes(), 8);
    assert_eq!(
        texture.source_view_format().unwrap(),
        SourceViewFormat::Bc4RUnorm
    );
    assert_eq!(texture.source_view_format().unwrap().dxgi_format(), 80);
    assert_eq!(
        texture
            .mips
            .iter()
            .map(|m| (m.width, m.height, m.bytes.len()))
            .collect::<Vec<_>>(),
        [(5, 7, 32), (2, 3, 8), (1, 1, 8)]
    );
    assert_eq!(&*texture.mips[0].bytes, &source[60..92]);
    assert_eq!(&*texture.mips[1].bytes, &source[92..100]);
    assert_eq!(&*texture.mips[2].bytes, &source[100..108]);
    assert!(
        texture
            .rgba8(0)
            .unwrap_err()
            .to_string()
            .contains("RGBA conversion unsupported")
    );
}

/// liquid: original tag 65 = BC5_UNORM (typed DXGI 83), 16-byte blocks, raw mips only.
#[test]
fn bc5_preserves_full_mips_and_exact_two_channel_view() {
    let source = fixture(65, 5, 7, 3, 16);
    let texture = read_texture(&source).unwrap();
    assert_eq!(texture.format, Format::Bc5);
    assert_eq!((texture.format.block_dimensions(), texture.format.block_bytes()), ((4, 4), 16));
    assert_eq!(texture.source_view_format().unwrap(), SourceViewFormat::Bc5RgUnorm);
    assert_eq!(texture.source_view_format().unwrap().dxgi_format(), 83);
    assert_eq!(
        texture.mips.iter().map(|m| (m.width, m.height, m.bytes.len())).collect::<Vec<_>>(),
        [(5, 7, 64), (2, 3, 16), (1, 1, 16)]
    );
    assert!(texture.rgba8(0).unwrap_err().to_string().contains("RGBA conversion unsupported"));
    // A tag-65 file with BC4-sized mips is refused.
    assert!(read_texture(&fixture(65, 5, 7, 3, 8)).is_err());
}

#[test]
fn wrong_tag_type_and_truncated_or_invalid_bc4_mips_fail_explicitly() {
    let valid = fixture(63, 5, 7, 3, 8);
    for length in [0, 43, 59, valid.len() - 1] {
        assert!(read_texture(&valid[..length]).is_err());
    }
    let mut bad = valid.clone();
    put(&mut bad, 4, 64);
    assert!(
        read_texture(&bad)
            .unwrap_err()
            .to_string()
            .contains("Unsupported original texture format 64")
    );
    let mut bad = valid.clone();
    put(&mut bad, 40, (-8i32) as u32);
    assert!(read_texture(&bad).is_err());
    let mut bad = valid.clone();
    put(&mut bad, 40, i32::MAX as u32);
    assert!(read_texture(&bad).is_err());
    let mut bad = valid.clone();
    put(&mut bad, 36, 64);
    assert!(read_texture(&bad).is_err());
    let mut bad = valid.clone();
    put(&mut bad, 36, 16);
    assert!(read_texture(&bad).is_err());
    let mut bc1 = valid;
    put(&mut bc1, 4, 57);
    let mut bc1 = read_texture(&bc1).unwrap();
    assert_eq!(bc1.format, Format::Bc1);
    assert_eq!(
        bc1.source_view_format().unwrap(),
        SourceViewFormat::Bc1RgbaUnorm
    );
    // Equal BC1/BC4 block geometry does not authorize reinterpreting its type.
    bc1.source_format = 63;
    assert!(bc1.source_view_format().is_err());
}

#[test]
fn existing_source_bc_views_remain_distinct() {
    for (tag, block, format, dxgi) in [
        (57, 8, Format::Bc1, 71),
        (58, 8, Format::Bc1, 72),
        (61, 16, Format::Bc3, 77),
        (62, 16, Format::Bc3, 78),
    ] {
        let texture = read_texture(&fixture(tag, 4, 4, 1, block)).unwrap();
        assert_eq!(texture.format, format);
        assert_eq!(texture.source_view_format().unwrap().dxgi_format(), dxgi);
        assert_eq!(texture.rgba8(0).unwrap().len(), 64);
    }
}

#[test]
#[ignore = "Requires explicit local source inventory/retained foliage packet; no game data embedded"]
fn all_fourteen_original_bc4_chains_match_source_and_retained_packet() {
    use d2r_assets::source::AssetBytes;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{
        collections::BTreeSet,
        fs::File,
        io::{BufReader, Read, Seek, SeekFrom},
    };
    fn hash(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }
    fn word(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }
    #[derive(Clone)]
    struct PacketTexture {
        width: u32,
        height: u32,
        layers: u32,
        mips: u32,
        format: u32,
        lengths: Vec<usize>,
        hashes: Vec<String>,
    }
    struct Packet {
        file: BufReader<File>,
        length: u64,
        registered: Vec<PacketTexture>,
    }
    impl Packet {
        fn take(&mut self, n: usize) -> Vec<u8> {
            assert!(n <= 256 * 1024 * 1024);
            let at = self.file.stream_position().unwrap();
            assert!(at <= self.length && n as u64 <= self.length - at);
            let mut bytes = vec![0; n];
            self.file.read_exact(&mut bytes).unwrap();
            bytes
        }
        fn skip(&mut self, n: u64) {
            let at = self.file.stream_position().unwrap();
            assert!(at <= self.length && n <= self.length - at);
            self.file.seek(SeekFrom::Start(at + n)).unwrap();
        }
        fn u32(&mut self) -> u32 {
            word(&self.take(4), 0)
        }
        fn texture(&mut self) -> PacketTexture {
            let bytes = self.take(32);
            let h: Vec<_> = (0..8).map(|i| word(&bytes, i * 4)).collect();
            if h[2] == 0 {
                return self
                    .registered
                    .get(h[3] as usize)
                    .expect("Retained alias range")
                    .clone();
            }
            let count = if h[2] == 3 {
                h[6]
            } else {
                h[5].checked_mul(h[6]).unwrap()
            };
            assert!(count > 0 && count <= 2048);
            let mut t = PacketTexture {
                width: h[3],
                height: h[4],
                layers: h[5],
                mips: h[6],
                format: h[7],
                lengths: vec![],
                hashes: vec![],
            };
            for _ in 0..count {
                let length = u64::from_le_bytes(self.take(8).try_into().unwrap());
                assert!(length <= 256 * 1024 * 1024);
                if t.format == 80 {
                    let bytes = self.take(length as usize);
                    t.lengths.push(bytes.len());
                    t.hashes.push(hash(&bytes));
                } else {
                    self.skip(length);
                }
            }
            self.registered.push(t.clone());
            t
        }
    }
    let inventory_path = std::env::var("D2R_BC4_INVENTORY").expect("Explicit pinned inventory");
    let inventory_bytes = std::fs::read(&inventory_path).unwrap();
    assert_eq!(
        hash(&inventory_bytes),
        "66042a4c0a4173231248ed61dda404aa0d307e43e0a4c152e8c42009765a7468"
    );
    let inventory: Value = serde_json::from_slice(&inventory_bytes).unwrap();
    let mut report = vec![];
    let mut expected_chains = vec![];
    let mut total_mips = 0;
    for (logical, record) in inventory["textures"].as_object().unwrap() {
        if record["sourceFormat"] != 63 {
            continue;
        }
        let reference = &record["reference"];
        let bytes = std::fs::read(reference["path"].as_str().unwrap()).unwrap();
        assert_eq!(bytes.len() as u64, reference["bytes"].as_u64().unwrap());
        assert_eq!(hash(&bytes), reference["sha256"].as_str().unwrap());
        let texture = read_texture(&bytes).unwrap();
        assert_eq!(texture.format, Format::Bc4);
        assert_eq!(
            texture.source_view_format().unwrap(),
            SourceViewFormat::Bc4RUnorm
        );
        assert_eq!(texture.source_view_format().unwrap().dxgi_format(), 80);
        assert_eq!(texture.width as u64, record["width"].as_u64().unwrap());
        assert_eq!(texture.height as u64, record["height"].as_u64().unwrap());
        assert_eq!(texture.mips.len() as u64, record["mips"].as_u64().unwrap());
        assert_eq!(record["uses"], json!([[13, "BackscatterTexture"]]));
        assert!(texture.rgba8(0).is_err());
        let mut mips = vec![];
        let mut hashes = vec![];
        let mut lengths = vec![];
        for (i, mip) in texture.mips.iter().enumerate() {
            let at = 36 + i * 8;
            let length = word(&bytes, at) as usize;
            let relative = word(&bytes, at + 4) as i32 as i64;
            let offset = at as i64 + 4 + relative;
            assert!(offset >= 0);
            assert_eq!(
                &*mip.bytes,
                &bytes[offset as usize..offset as usize + length]
            );
            assert_eq!(
                length,
                mip.width.div_ceil(4) as usize * mip.height.div_ceil(4) as usize * 8
            );
            hashes.push(hash(&mip.bytes));
            lengths.push(length);
            mips.push(json!({"level":i,"width":mip.width,"height":mip.height,"bytes":length,"sha256":hashes.last().unwrap(),"source_payload_exact":true}));
        }
        total_mips += mips.len();
        expected_chains.push((
            logical.clone(),
            texture.width,
            texture.height,
            lengths,
            hashes,
        ));
        report.push(json!({"logical":logical,"source_sha256":AssetBytes::new(logical.as_str(),bytes).sha256_hex(),"source_format":63,"typed_format":"Bc4","view":"Bc4RUnorm","dxgi":80,"mips":mips}));
    }
    assert_eq!(report.len(), 14);
    let packet_path = std::env::var("D2R_BC4_PACKET").expect("Explicit retained foliage packet");
    let file = File::open(&packet_path).unwrap();
    let length = file.metadata().unwrap().len();
    let mut p = Packet {
        file: BufReader::new(file),
        length,
        registered: vec![],
    };
    assert_eq!(p.take(8), b"BMMP2101");
    let header = p.take(20);
    let draws = word(&header, 16);
    assert_eq!(draws, 263);
    p.skip(28 * 1536 + word(&header, 8) as u64 * 28 + word(&header, 12) as u64 * 4);
    let globals = p.u32();
    assert!(globals <= 1024);
    for _ in 0..globals {
        p.texture();
    }
    let mut actual_chains = vec![];
    for _ in 0..draws {
        let vertices = p.u32();
        let indices = p.u32();
        p.skip(28 * 1536 + vertices as u64 * 24 + indices as u64 * 4);
        assert_eq!(p.u32(), 4);
        for _ in 0..4 {
            let t = p.texture();
            if t.format == 80 {
                assert_eq!(t.layers, 1);
                assert_eq!(t.lengths.len(), t.mips as usize);
                actual_chains.push(t);
            }
        }
    }
    assert_eq!(p.u32(), 0);
    assert_eq!(p.file.stream_position().unwrap(), length);
    let mut matched = BTreeSet::new();
    for (logical, width, height, lengths, hashes) in expected_chains {
        assert!(
            actual_chains.iter().any(|t| t.width == width
                && t.height == height
                && t.lengths == lengths
                && t.hashes == hashes),
            "BC4 chain missing from retained packet: {logical}"
        );
        matched.insert(logical);
    }
    assert_eq!(matched.len(), 14);
    let output = std::env::var("D2R_BC4_REPORT").expect("Explicit report output");
    let result = json!({"stage":"assets03_actual_bc4_mip_admission","platform":std::env::consts::OS,"inventory_sha256":hash(&inventory_bytes),"textures":report,"texture_count":14,"mip_count":total_mips,"retained_packet":{"path":packet_path,"bytes":length,"foliage_draws":draws,"bc4_draw_bindings":actual_chains.len(),"all14chains_exact_mip_lengths_and_sha256":true},"rgba_conversion":"explicitly unsupported","gpu_calls":0,"device_support_proved":false});
    std::fs::write(output, serde_json::to_vec_pretty(&result).unwrap()).unwrap();
}
