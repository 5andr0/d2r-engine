//! One source preload and one CPU batch for every bank and foliage packet in the pinned catalogue.
use d2r_map::generation::{
    stream_source::PacketKind,
    window_packets::{Family, RingOutputs, WindowInputs, WindowScene, packet, retained_ring_dir},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufReader, Read},
    path::{Path, PathBuf},
};

type Any = Box<dyn std::error::Error>;

fn read_json(path: impl AsRef<Path>) -> Result<Value, Any> {
    Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
}

fn compare_wire(packet: &packet::PacketSpans, flat: &[u8], path: &Path) -> Result<(), Any> {
    let mut file = BufReader::new(File::open(path)?);
    let mut scratch = vec![0; 1024 * 1024];
    if flat.len() != packet.len() {
        return Err("flat and direct lengths differ".into());
    }
    let mut offset = 0;
    for chunk in packet.chunks() {
        for part in chunk.chunks(scratch.len()) {
            file.read_exact(&mut scratch[..part.len()])?;
            if flat.get(offset..offset + part.len()) != Some(part) {
                return Err(format!(
                    "flat exporter differs from direct packet in chunk at {offset}"
                )
                .into());
            }
            if let Some(i) = part.iter().zip(&scratch).position(|(a, b)| a != b) {
                return Err(format!("wire differs at {}", offset + i).into());
            }
            offset += part.len();
        }
    }
    if file.read(&mut scratch)? != 0 {
        return Err("extra bytes in reference".into());
    }
    Ok(())
}

#[test]
#[ignore = "requires pipeline17 sources and native-host17 pinned catalogue (D2R_WINDOW_FIXTURE_ROOT)"]
fn direct_packets_match_all_pinned_rows() -> Result<(), Any> {
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT")?);
    let owner = read_json(
        root.join("artifacts/blood-moor-endless151/service52/native-host17/actual02/owner.json"),
    )?;
    let manifest = read_json(
        owner["active"]["runtimeStorage"]["manifest"]["path"]
            .as_str()
            .ok_or("manifest")?,
    )?;
    let rows = manifest["windows"].as_object().ok_or("windows")?;
    assert_eq!(rows.len(), 6);
    d2r_map::generation::stamp_order::pin_forward();
    let inputs = WindowInputs::retained_region5(&root)?;
    let assembly =
        read_json(root.join("artifacts/blood-moor-endless151/pipeline17/region-5/assembly.json"))?;
    let scene = WindowScene::new(inputs.catalog.clone(), &[&assembly])?;
    let mut failures = Vec::new();
    for (name, row) in rows {
        let (x, z) = name.split_once('-').ok_or("key")?;
        let key = [x.parse()?, z.parse()?];
        let ring = RingOutputs::load(&retained_ring_dir(&root, key))?;
        let terrain = scene.terrain(key);
        for (role, family, kind) in [
            ("bank", Family::Bank, PacketKind::Bank),
            ("foliage", Family::Foliage, PacketKind::Foliage),
        ] {
            let result = (|| -> Result<(), Any> {
                let item = row["inputs"]
                    .as_array()
                    .ok_or("inputs")?
                    .iter()
                    .find(|i| i["role"] == role)
                    .ok_or("role")?;
                let reference = read_json(item["reference"]["path"].as_str().ok_or("reference")?)?;
                let (packet, stats) = packet::build_spans(
                    family,
                    &scene,
                    &inputs.camera,
                    &inputs.base,
                    &ring,
                    key,
                    &terrain,
                )?;
                let original = Path::new(
                    item["provenance"]["sourcePacket"]["path"]
                        .as_str()
                        .ok_or("original")?,
                );
                let (flat, flat_stats) = packet::build_shared(
                    family,
                    &scene,
                    &inputs.camera,
                    &inputs.base,
                    &ring,
                    key,
                    &terrain,
                )?;
                if flat_stats.draws != stats.draws {
                    return Err("draw counts differ".into());
                }
                compare_wire(&packet, &flat, original)?;
                drop(flat);
                let converted = packet.convert(kind, &|_| false)?;
                let meta = &converted.metadata;
                for field in ["assets", "spans", "textureUses"] {
                    if meta[field] != reference[field] {
                        return Err(format!("{field} differs").into());
                    }
                }
                for field in ["legacy", "thin"] {
                    for key in ["bytes", "sha256"] {
                        if meta[field][key] != reference[field][key] {
                            return Err(format!("{field}.{key} differs").into());
                        }
                    }
                }
                if meta["legacy"]["sha256"] != item["logical"]["sha256"] {
                    return Err("logical receipt differs".into());
                }
                for (sha, snapshot) in converted.payloads {
                    let s = snapshot.ok_or("missing source payload")?;
                    if <[u8; 32]>::from(Sha256::digest(s.bytes())) != sha {
                        return Err("payload bytes differ".into());
                    }
                }
                println!(
                    "{name} {role} {} bytes, {} draws, SHA {}",
                    packet.len(),
                    stats.draws,
                    meta["legacy"]["sha256"]
                );
                Ok(())
            })();
            if let Err(e) = result {
                failures.push(format!("{name} {role}: {e}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
