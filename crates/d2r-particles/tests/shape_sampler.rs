//! shape_sampler: Shape sampler decode under the D2R native registration order.
//! Reads the installed particle programs (`D2R_GAME_FILES`).
use d2r_particles::pvm::asset::Model;
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig};
use std::sync::Arc;

const PARTICLES: &str = "data/hd/vfx/particles/";

fn read(rel: &str) -> Vec<u8> {
    d2r_assets::gamefiles::require().read_io(rel).unwrap_or_else(|e| panic!("{rel}: {e}"))
}
/// Every installed particle program, sorted: (path below `data/hd/vfx/particles/`, bytes).
fn particle_files() -> Vec<(String, Vec<u8>)> {
    let mut rels: Vec<&str> =
        d2r_assets::gamefiles::require().paths().filter(|p| p.starts_with(PARTICLES) && p.ends_with(".particles")).collect();
    rels.sort_unstable();
    rels.into_iter().map(|p| (p[PARTICLES.len()..].to_owned(), read(p))).collect()
}
fn shapes(bytes: &[u8]) -> Vec<Vec<(String, String)>> {
    let m = Model::read(bytes).expect("PKB read");
    m.objects
        .iter()
        .filter(|o| o.kind == "CParticleNodeSamplerData_Shape")
        .map(|o| {
            o.fields
                .iter()
                .filter(|f| f.name != "WorkspacePosition")
                .map(|f| {
                    let v = match f.kind {
                        "float" => format!("{}", f32::from_le_bytes(f.bytes[..4].try_into().unwrap())),
                        "int" => format!("{}", i32::from_le_bytes(f.bytes[..4].try_into().unwrap())),
                        "uint" => format!("{}", u32::from_le_bytes(f.bytes[..4].try_into().unwrap())),
                        "bool" => format!("{}", f.bytes[0] != 0),
                        "float3" => format!("{:?}", (0..3).map(|i| f32::from_le_bytes(f.bytes[i * 4..i * 4 + 4].try_into().unwrap())).collect::<Vec<_>>()),
                        "string" => f.string.as_str().to_owned(),
                        _ => format!("{:02x?}", f.bytes),
                    };
                    (f.name.to_owned(), v)
                })
                .collect()
        })
        .collect()
}

/// Every stored Shape field decodes to a plausible value: ShapeType 0..=6, SampleDimensionality 1..=3, finite
/// non-negative radii/height. Prints one line per Shape object (census).
#[test]
fn shape_fields_decode_plausibly_in_every_particle_file() {
    let files = particle_files();
    let (mut objects, mut bad) = (0, Vec::new());
    for (rel, bytes) in &files {
        for s in shapes(bytes) {
            objects += 1;
            println!("{rel}: {s:?}");
            for (n, v) in &s {
                let ok = match n.as_str() {
                    "ShapeType" => v.parse::<i32>().is_ok_and(|t| (0..=6).contains(&t)),
                    "SampleDimensionality" => v.parse::<u32>().is_ok_and(|t| (1..=3).contains(&t)),
                    "Radius" | "InnerRadius" | "NormalizedInnerRadius" | "Height" => v.parse::<f32>().is_ok_and(|x| x.is_finite() && x >= 0.0 && (x == 0.0 || x > 1e-30)),
                    _ => true,
                };
                if !ok {
                    bad.push(format!("{rel}: {n} = {v}"));
                }
            }
        }
    }
    println!("{objects} Shape objects in {} files", files.len());
    assert!(objects > 0);
    assert!(bad.is_empty(), "implausible Shape values: {bad:#?}");
}

/// shape_frame: every installed program that holds a Shape sampler declares the CoordinateSystem tuple
/// (1,3,4) = native selector 0 (right-handed Y-up), so all its Shape samplers bind with `y_up`. The bind stores the
/// authored Position in the reference's Z-up frame, `(x, y, z) -> (x, -z, y)`, and the Y-up hand-over maps it back,
/// so any authored offset, off-axis ones included, reaches the graph unchanged (unit test
/// `shape_frame::rotation_and_translation_follow_the_reference_then_the_frame_transition`). Here every bound
/// sampler's Position, mapped back, must be an authored Position of its file. Off-axis authored Positions are
/// listed (installed census: mostly pure Y offsets; `env/act2/arcane/fx_nebula` has (0, 0, 0.00205)).
#[test]
fn installed_shape_graphs_are_y_up() {
    use d2r_particles::pvm::bind::SamplerKind;
    let (mut programs, mut samplers, mut off_axis) = (0, 0, 0);
    for (f, bytes) in &particle_files() {
        let s = shapes(bytes);
        if s.is_empty() {
            continue;
        }
        let authored: Vec<[f32; 3]> = s
            .iter()
            .map(|o| match o.iter().find(|(n, _)| n == "Position") {
                Some((_, v)) => {
                    let p: Vec<f32> = v.trim_matches(|c| c == '[' || c == ']').split(',').map(|x| x.trim().parse().unwrap()).collect();
                    [p[0], p[1], p[2]]
                }
                None => [0.0; 3],
            })
            .collect();
        for p in authored.iter().filter(|p| p[0] != 0.0 || p[2] != 0.0) {
            off_axis += 1;
            println!("{f}: off-axis Shape Position {p:?}");
        }
        let Ok(program) = EffectProgram::bind(bytes) else { continue };
        programs += 1;
        for l in &program.layers {
            for smp in &l.samplers {
                if let SamplerKind::Shape(sh) = &smp.kind {
                    samplers += 1;
                    assert!(sh.y_up, "{f}: Shape sampler {} not bound Y-up", smp.name);
                    let b = sh.position;
                    let graph = [b[0], b[2], -b[1]];
                    assert!(authored.contains(&graph), "{f}: Shape sampler {} Position {graph:?} (bound {b:?}) is not an authored Position {authored:?}", smp.name);
                }
            }
        }
    }
    println!("{programs} programs, {samplers} bound Shape samplers, all Y-up; {off_axis} off-axis authored Positions");
    assert!(programs > 0 && samplers > 0);
}

/// The Meteor target indicator (packaging cast-sorc) binds and simulates under the approved inspection host
/// inputs (seed 1 default config, dt 1/60) for 300 frames: no `samplePosition shape type` fatal.
#[test]
fn meteor_target_indicator_simulates_300_frames() {
    for name in ["vfx_meteor_target_indicator.particles", "vfx_meteor_target_indicator_vampiremeteor.particles"] {
        let bytes = read(&format!("{PARTICLES}missiles/meteor_target_indicator/{name}"));
        let s = shapes(&bytes);
        assert!(s.iter().any(|o| o.contains(&("ShapeType".into(), "3".into())) && o.contains(&("Radius".into(), "0.6".into())) && o.contains(&("InnerRadius".into(), "0.4".into()))), "{name}: cylinder r 0.6 inner 0.4 expected, got {s:?}");
        let program = Arc::new(EffectProgram::bind(&bytes).expect("bind"));
        let mut inst = EffectInstance::new(program, InstanceConfig { allow_reference_stubs: true, ..Default::default() }).expect("instance");
        let mut peak = 0usize;
        for frame in 0..300 {
            inst.tick_frame(1.0 / 60.0).unwrap_or_else(|e| panic!("{name} frame {frame}: {}", e.0));
            peak = peak.max((0..inst.layer_count()).map(|l| inst.alive(l)).sum());
        }
        println!("{name}: 300 frames, peak alive {peak}");
        assert!(peak > 0);
    }
}

/// Census aid: FNV-1a hash of every particle register word over 120 frames, per file that holds a Shape
/// sampler (`--ignored shape_effect_state_hashes`). Used to list which effects change between two builds.
#[test]
#[ignore = "census tool: prints the per-file state hashes to compare two builds"]
fn shape_effect_state_hashes() {
    for (rel, bytes) in &particle_files() {
        if shapes(bytes).is_empty() {
            continue;
        }
        let Ok(program) = EffectProgram::bind(bytes) else { continue };
        let Ok(mut inst) = EffectInstance::new(Arc::new(program), InstanceConfig { allow_reference_stubs: true, ..Default::default() }) else { continue };
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut err = String::new();
        for _ in 0..120 {
            if let Err(e) = inst.tick_frame(1.0 / 60.0) {
                err = e.0;
                break;
            }
            for p in &inst.pools {
                for q in &p.particles {
                    for bank in &q.regs {
                        for rv in bank {
                            for w in rv.l {
                                h = (h ^ w as u64).wrapping_mul(0x100_0000_01b3);
                            }
                        }
                    }
                }
            }
        }
        println!("HASH {rel} {h:016x} {err}");
    }
}
