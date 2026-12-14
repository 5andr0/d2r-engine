//! Reuse frozen source pool fixture; no network or game files involved.
use d2r_assets::{
    pool::{Pool, hex, md5},
    source::AssetSource,
};
use std::path::Path;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 3 {
        return Err("Usage: pool_parity frozen-pool-controls-directory output.json".into());
    }
    let root = Path::new(&args[1]);
    let mut build = String::new();
    let mut cdn = String::new();
    for a in std::fs::read_dir(root.join("pool/config"))? {
        for b in std::fs::read_dir(a?.path())? {
            for file in std::fs::read_dir(b?.path())? {
                let file = file?;
                let bytes = std::fs::read(file.path())?;
                let text = String::from_utf8(bytes)?;
                if text.contains("build-name") {
                    build = file.file_name().to_string_lossy().to_string();
                }
                if text.contains("archives") {
                    cdn = file.file_name().to_string_lossy().to_string();
                }
            }
        }
    }
    let mut results = vec![];
    for (name, success) in [
        ("pool", true),
        ("missing-archive", false),
        ("broken-content", false),
        ("config-bad", false),
        ("ambiguous", true),
    ] {
        let result = (|| -> d2r_assets::Result<_> {
            let mut pool = Pool::new(root.join(name), &build, &cdn)?;
            pool.read("data/test.txt")
        })();
        assert_eq!(result.is_ok(), success, "{name}: {result:?}");
        let outcome = match result {
            Ok(bytes) => {
                let expected =
                    std::fs::read(root.join("archive-zlib-chunked/extracted-resource.bin"))?;
                assert_eq!(bytes.bytes(), &expected);
                serde_json::json!({"bytes":bytes.bytes().len(),"md5":hex(&md5(bytes.bytes())),"sha256":bytes.sha256_hex(),"byte_identical_frozen_native_output":true})
            }
            Err(error) => serde_json::json!({"rejection":error.to_string()}),
        };
        results
            .push(serde_json::json!({"fixture":name,"expected_success":success,"outcome":outcome}));
    }
    let report = serde_json::json!({"stage":"rust_offline_pool_frozen_native_fixture_controls","build_config":build,"cdn_config":cdn,"original_game_content":false,"network_calls":0,"controls":results,"scope":"Frozen source archive index, zlib chunk table, encoding and root fixture; explicit build/CDN pins; not actual mirror completeness"});
    std::fs::write(&args[2], serde_json::to_vec_pretty(&report)?)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
