//! The original vs_popcorn_uber_mesh_v permutations behind the precise raw/sample/shift rules
//! (part0 2babfc57, wrist mesh 3059305c, Diablo fire mesh 970e7dc3, and the oblivion-knight effect VS
//! e98c2fa1 / 6a3ac76c) through the lift and the controlled SPIR-V carrier (CPU, private DXBC).
use crate::precision_carrier::prepare_spirv;
use sha2::Digest;

fn hex(b: &[u8]) -> String { format!("{:x}", sha2::Sha256::digest(b)) }

/// One line per DXBC file: lift/prepare outcome and digests of the prepared words, the precision
/// receipt, the carrier correspondence and the final module (serialized payload) (`D2R_POPCORN_DIR`; optional `D2R_POPCORN_OUT` for the lines and
/// `D2R_POPCORN_JSON` for the private serialized payloads).
#[test]
#[ignore = "requires D2R_POPCORN_DIR (original vs_popcorn_uber_mesh_v DXBC files, private)"]
fn popcorn_vertex_programs_prepare() {
    let dir = std::path::PathBuf::from(std::env::var_os("D2R_POPCORN_DIR").expect("D2R_POPCORN_DIR"));
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "dxbc")).collect();
    files.sort();
    let mut out = String::new();
    let mut loads = vec![];
    for f in files {
        let bytes = std::fs::read(&f).unwrap();
        let line = match iridia_dxbc::lift(&bytes) {
            Err(e) => format!("{} lift-error {e}", hex(&bytes)),
            Ok(p) => match prepare_spirv(&p, &Default::default()) {
                Err(e) => format!("{} prepare-error {e}", hex(&bytes)),
                Ok(c) => {
                    let payload = crate::shader_payload::ShaderPayload::controlled(&c).expect("payload identity");
                    let words: Vec<u8> = c.words().iter().flat_map(|w| w.to_le_bytes()).collect();
                    let raw: Vec<_> = c.raw_loads().iter().map(|j| (j.source_word, j.component_ids.len())).collect();
                    loads.push((hex(&bytes)[..8].to_owned(), raw.clone()));
                    if let Some(d) = std::env::var_os("D2R_POPCORN_JSON") {
                        std::fs::write(std::path::Path::new(&d).join(format!("{}.payload.private.json", hex(&bytes))), serde_json::to_vec_pretty(&payload).unwrap()).unwrap();
                    }
                    // the serialized payload carries the words, the receipt, the correspondence and the final module
                    format!("{} ok words {} payload {} raw {raw:?}", hex(&bytes), hex(&words), hex(&serde_json::to_vec(&payload).unwrap()))
                }
            },
        };
        println!("{line}");
        out += &line;
        out.push('\n');
    }
    if let Some(o) = std::env::var_os("D2R_POPCORN_OUT") { std::fs::write(o, out).unwrap(); }
    // The oblivion-knight effect VS prepare with the same six loads (one scalar) as the wrist mesh
    for (prefix, words) in [
        ("2babfc57", vec![(128, 4), (207, 4), (283, 4), (292, 4)]),
        ("3059305c", vec![(120, 4), (195, 1), (255, 4), (334, 4), (410, 4), (419, 4)]),
        ("970e7dc3", vec![(126, 4), (201, 1), (247, 4), (326, 4), (402, 4), (411, 4)]),
        ("e98c2fa1", vec![(123, 4), (205, 1), (265, 4), (344, 4), (420, 4), (429, 4)]),
        ("6a3ac76c", vec![(120, 4), (202, 1), (262, 4), (341, 4), (417, 4), (426, 4)]),
    ] {
        if dir.read_dir().unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(prefix)) {
            assert!(loads.contains(&(prefix.to_owned(), words)), "{prefix}: {loads:?}");
        }
    }
}

fn original(prefix: &str) -> Vec<u8> {
    let dir = std::path::PathBuf::from(std::env::var_os("D2R_POPCORN_DIR").expect("D2R_POPCORN_DIR"));
    let hits: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix)).collect();
    assert_eq!(hits.len(), 1, "{prefix}");
    let bytes = std::fs::read(&hits[0]).unwrap();
    assert!(hex(&bytes).starts_with(prefix));
    bytes
}
/// Byte offset of SHEX token `word` (word 0 is the version token).
fn shex_word(dxbc: &[u8], word: usize) -> usize {
    let u = |at: usize| u32::from_le_bytes(dxbc[at..at + 4].try_into().unwrap()) as usize;
    let chunk = (0..u(28)).map(|c| u(32 + 4 * c)).find(|&o| &dxbc[o..o + 4] == b"SHEX").expect("SHEX chunk");
    chunk + 8 + 4 * word
}
fn refusal(dxbc: &[u8], edits: &[(usize, u32)]) -> String {
    let mut b = dxbc.to_vec();
    for &(word, value) in edits {
        let at = shex_word(&b, word);
        b[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    match iridia_dxbc::lift(&b) {
        Ok(_) => "admitted".into(),
        Err(e) => {
            let e = e.to_string();
            let reason = e.split("reason: \"").nth(1).and_then(|r| r.split('"').next()).unwrap_or(&e).to_owned();
            let word = e.strip_prefix("DXBC at word ").and_then(|r| r.split(':').next()).unwrap_or("?");
            format!("{word} {reason}")
        }
    }
}

/// A differing token form at the place of each admitted precise form of the wrist mesh (3059305c) is
/// refused with the error the source-keyed tables gave for it (the same test passes on the
/// earlier source-keyed patch set). Offsets: raw declaration word 18 (sampler declaration word 15), vector
/// load 120, scalar load 195, sample 143, shift 113.
#[test]
#[ignore = "requires D2R_POPCORN_DIR (original vs_popcorn_uber_mesh_v DXBC files, private)"]
fn differing_precise_forms_are_refused_with_the_same_errors() {
    let wrist = original("3059305c");
    assert_eq!(refusal(&wrist, &[]), "admitted");
    const DECL: &str = "PreciseRawDeclarationProvenanceUnsupported";
    const LOAD: &str = "PreciseRawLoadProvenanceUnsupported";
    const SAMPLE: &str = "PreciseSample648DeclarationUnsupported";
    const SHIFT: &str = "PreciseLogicalShiftDomainUnsupported";
    let cases: &[(&str, &[(usize, u32)], &str)] = &[
        // raw_loads
        ("second raw declaration (t5 in place of dcl_sampler s0)", &[(15, 50331809), (16, 1077248), (17, 5)], DECL),
        ("raw declaration of another register (t5)", &[(20, 5)], DECL),
        ("vector load from another register (t5)", &[(128, 5)], LOAD),
        ("vector load destination mask .xyz", &[(123, 0x100072)], LOAD),
        ("vector load source swizzle .yzwx", &[(127, 0x107396)], LOAD),
        ("scalar load source swizzle .yyyy", &[(202, 0x107556)], LOAD),
        ("scalar load destination mask .z", &[(198, 0x100042)], LOAD),
        ("scalar load address from an input register", &[(200, 0x10100a)], LOAD),
        // sample648
        ("sample from another image (t17)", &[(151, 17)], SAMPLE),
        ("sample into another register (r2.w)", &[(147, 2)], SAMPLE),
        // bits (wrist shift)
        ("shift by 3", &[(119, 3)], SHIFT),
        ("shift into another register (r1.w)", &[(115, 1)], SHIFT),
    ];
    let mut wrong = vec![];
    for (name, edits, reason) in cases {
        let got = refusal(&wrist, edits);
        println!("{name}: {got}");
        if !got.ends_with(reason) { wrong.push(format!("{name}: {got}, expected {reason}")); }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
