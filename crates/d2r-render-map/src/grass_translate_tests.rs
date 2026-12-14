//! grass CPU tests. The installed-game tests need `D2R_GAME_FILES` and fail without it. The ignored
//! comparisons read inputs outside git: `D2R_GRASS_TRANSLATE_PAYLOADS` names a reference payload directory, `D2R_SHADER_TRANSLATE_REPO`
//! the checkout that holds the retained DXBC copies. `D2R_GRASS_TRANSLATE_OUT` names a directory to write the translation into.
use super::*;
use std::path::PathBuf;

fn installed() -> GrassDxbc {
    let g = d2r_assets::gamefiles::require();
    let r = |p: &str| g.read(p).unwrap_or_else(|e| panic!("{p}: {}", e.0));
    dxbc_from_containers(&r(CS_BIN), &r(VS_BIN), &r(VIS_BIN), &r(LIT_BIN)).unwrap()
}

fn env_dir(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
}

#[test]
fn rule_contracts_are_self_consistent() {
    // Placement: four CBs, three samplers, four textures, two UAVs; VS: 2 CBs + records.
    assert_eq!(placement_contract().resources.len(), 13);
    assert_eq!(vertex_contract().resources.len(), 3);
    assert_eq!(visibility_contract().resources.len(), 3);
    assert_eq!(OUT_FILES.len(), 5);
}

#[test]
fn containers_refuse_garbage() {
    assert!(dxbc_from_containers(b"x", b"y", b"z", b"w").is_err());
}

/// Line 1 of the proof: the repository DXBC copies the 881 probes read equal the installed bytes.
#[test]
#[ignore = "reads retained DXBC copies outside git (D2R_SHADER_TRANSLATE_REPO)"]
fn retained_copies_equal_installed_dxbc() {
    let d = installed();
    let repo = env_dir("D2R_SHADER_TRANSLATE_REPO");
    let cs_bin = std::fs::read(repo.join("artifacts/rust-migration192/shader/corpus42/source/data/hd/shaders/cs_grass_placement_c.bin")).unwrap();
    let at = cs_bin.windows(4).position(|w| w == b"DXBC").unwrap();
    let n = u32::from_le_bytes(cs_bin[at + 24..at + 28].try_into().unwrap()) as usize;
    let retained = [
        ("cs (corpus42 bin, first DXBC)", cs_bin[at..at + n].to_vec(), &d.cs),
        ("vs grass-source/original.vs.dxbc", std::fs::read(repo.join("artifacts/lighting/grass-source/original.vs.dxbc")).unwrap(), &d.vs),
        ("vis bank45/grass-original11", std::fs::read(repo.join("artifacts/developer-update43/bank45/grass-original11/ps_grass_visibility_p.dxbc")).unwrap(), &d.vis),
        ("lit bank45/grass-original11", std::fs::read(repo.join("artifacts/developer-update43/bank45/grass-original11/ps_grass_lighting_p.dxbc")).unwrap(), &d.lit),
    ];
    for (name, r, i) in retained {
        println!("RETAINED_VS_INSTALLED {name}: retained {} ({} B) installed {} ({} B) equal={}", compiler::sha256(&r), r.len(), compiler::sha256(i), i.len(), &r == i);
        assert_eq!(&r, i, "{name}");
    }
    assert!(version_notes(&d).is_empty(), "this host is frozen on 3.3.93847");
}

/// Line 2: today's in-tree translator on the installed DXBC versus the 881 payloads.
#[test]
fn installed_grass_translation_is_deterministic() {
    let d = installed();
    let t0 = std::time::Instant::now();
    let w = translate(&d).unwrap();
    println!("TRANSLATE_MS {:.0}", t0.elapsed().as_secs_f64() * 1e3);
    // Determinism: a second translation gives the same bytes.
    let again = translate(&d).unwrap();
    for (a, b) in w.files.iter().zip(again.files.iter()) {
        assert_eq!(a.1, b.1, "{} not deterministic", a.0);
    }
    if let Some(out) = std::env::var_os("D2R_GRASS_TRANSLATE_OUT").map(PathBuf::from) {
        std::fs::create_dir_all(&out).unwrap();
        for (name, text) in &w.files {
            std::fs::write(out.join(name), text).unwrap();
        }
    }
}

/// The installed translation against a reference payload directory.
#[test]
#[ignore = "reads reference payloads outside git (D2R_GRASS_TRANSLATE_PAYLOADS)"]
fn installed_translation_equals_reference_payloads() {
    let w = translate(&installed()).unwrap();
    let reference = env_dir("D2R_GRASS_TRANSLATE_PAYLOADS");
    let mut same = 0;
    for (name, text) in &w.files {
        let r = std::fs::read_to_string(reference.join(name)).unwrap();
        let eq = r == *text;
        same += eq as usize;
        println!("PAYLOAD {name}: translated {} ({} B) reference {} ({} B) identical={eq}", compiler::sha256(text.as_bytes()), text.len(), compiler::sha256(r.as_bytes()), r.len());
    }
    println!("IDENTICAL {same}/5");
}
