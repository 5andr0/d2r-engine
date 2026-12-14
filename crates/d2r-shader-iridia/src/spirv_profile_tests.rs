//! The internal SPIR-V interchange is independent of the Cargo build profile.
//! `spv::Options::default()` adds `WriterFlags::DEBUG` only under `cfg!(debug_assertions)`;
//! release builds then emitted nameless words. These tests run unchanged in debug and
//! release (`cargo test --release`): the same flags, the same names and the same words.
//! Synthetic SM5 containers only.
use crate::shader_payload::ShaderPayload;
use crate::precision_carrier::{internal_spirv_options, INTERNAL_SPIRV_FLAGS};
use crate::stage_link::link_payload_pair;
use crate::topology_tests::{pixel_reading_texcoord0, vertex};
use iridia_naga as ir;
use sha2::{Digest, Sha256};

fn words(p: &ShaderPayload) -> &[u32] {
    match p {
        ShaderPayload::ControlledSpirv { words, .. } => words,
        _ => panic!("controlled SPIR-V payload"),
    }
}
fn digest(w: &[u32]) -> String {
    format!("{:x}", Sha256::digest(w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>()))
}
/// Count of OpName (5) and OpMemberName (6) instructions.
fn names(w: &[u32]) -> (usize, usize) {
    let (mut name, mut member, mut at) = (0, 0, 5);
    while at < w.len() {
        match w[at] & 0xffff {
            5 => name += 1,
            6 => member += 1,
            _ => {}
        }
        at += (w[at] >> 16) as usize;
    }
    (name, member)
}

#[test]
fn internal_writer_flags_are_stated_not_inherited() {
    let options = internal_spirv_options();
    assert_eq!(
        options.flags,
        ir::back::spv::WriterFlags::LABEL_VARYINGS | ir::back::spv::WriterFlags::DEBUG,
        "debug_assertions={}",
        cfg!(debug_assertions)
    );
    assert_eq!(options.flags, INTERNAL_SPIRV_FLAGS);
    assert_eq!(options.lang_version, (1, 2));
}

#[test]
fn controlled_pair_words_are_build_profile_independent() {
    let linked = link_payload_pair(&vertex(), &pixel_reading_texcoord0(), "triangle-list", true).unwrap();
    let (vw, fw) = (words(&linked.vertex), words(&linked.fragment));
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    // Debug names are emitted in every profile.
    assert!(names(vw).0 > 0 && names(vw).1 > 0, "{profile}: vertex names {:?}", names(vw));
    assert!(names(fw).0 > 0, "{profile}: fragment names {:?}", names(fw));
    // The reimported fragment keeps the input names the WGSL-form linkage ties to.
    let module = linked.fragment.module().unwrap();
    let arguments = &module.entry_points[0].function.arguments;
    assert!(!arguments.is_empty());
    assert!(arguments.iter().all(|a| a.name.as_deref().is_some_and(|n| !n.is_empty())), "{profile}: {arguments:?}");
    // Pinned words: one value for debug and release builds.
    assert_eq!(
        [digest(vw), digest(fw)],
        [
            "7d71852df31a37f61744189b914eb1be075f93f009f0c4f23f809e8510cb4f80".to_string(),
            "f8a5d39d91cceb6915d4f8592c27a674c090ad26895d9f4f4d7c457f1163d52e".to_string(),
        ],
        "{profile} build emitted different interchange words"
    );
}
