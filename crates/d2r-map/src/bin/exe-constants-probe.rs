//! One-off, warn-only check of the program constants we carry as our own
//! (`d2r_map::captured_inputs`): does the installed D2R.exe still contain them?
//!
//! Usage: `exe-constants-probe [path\to\D2R.exe]`
//! (default `C:\Program Files (x86)\Diablo II Resurrected\D2R.exe`).
//!
//! The tool only READS the given file. It prints found / not found per constant and its
//! aligned hit count in the read-only data section. It never
//! prints or writes bytes of the program, sends nothing anywhere, and always exits 0 when
//! the file is readable: the result is information, never a refusal.
//!
//! What can be checked on disk: the program's code section is encrypted in the installed
//! file (the data sections are plain), so only constants the code loads from the read-only
//! data section are visible. A "found" result therefore says the value still exists in the
//! program, not that the same code still uses it; a "not found" result is a strong sign
//! that a patch changed it. The sampler descriptor fields are code immediates and cannot be
//! checked on disk; only their LOD range vector is probed.
use std::process::ExitCode;

const DEFAULT_EXE: &str = r"C:\Program Files (x86)\Diablo II Resurrected\D2R.exe";

/// One probed constant: a byte pattern searched at its natural alignment in the
/// read-only data section.
struct Probe {
    group: &'static str,
    name: &'static str,
    pattern: Vec<u8>,
    align: usize,
    /// One-line reliability note printed with the result.
    note: &'static str,
}

fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn probes() -> Vec<Probe> {
    vec![
        Probe { group: "bloom", name: "bloom word 6 literal 0.0015625", pattern: f32s(&[0.0015625]), align: 4,
            note: "specific value; found = still in the program, not proof the bloom code uses it" },
        Probe { group: "exposure", name: "exposure numerator 0.18", pattern: f32s(&[0.18]), align: 4,
            note: "specific value; the formula's identifying constant" },
        Probe { group: "exposure", name: "exposure divisor 65.0", pattern: f32s(&[65.0]), align: 4,
            note: "fairly common value; weak alone" },
        Probe { group: "exposure", name: "exposure factor 10.0", pattern: f32s(&[10.0]), align: 4,
            note: "common value; only a missing result is informative" },
        Probe { group: "exposure", name: "exposure power base 2.0", pattern: f32s(&[2.0]), align: 4,
            note: "very common value; only a missing result is informative" },
        Probe { group: "samplers", name: "sampler LOD range vector (0, 16, 0, 0)", pattern: f32s(&[0.0, 16.0, 0.0, 0.0]), align: 16,
            note: "generic vector; the descriptor fields themselves are code immediates (not checkable on disk)" },
    ]
}

#[derive(Debug)]
struct Section {
    name: String,
    raw: std::ops::Range<usize>,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// PE section table (name and raw file range); `None` for a file that is not a PE image.
fn sections(b: &[u8]) -> Option<Vec<Section>> {
    if b.get(0..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(b, 0x3c)? as usize;
    if b.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let count = u16_at(b, pe + 6)? as usize;
    let optional = u16_at(b, pe + 20)? as usize;
    let mut out = Vec::new();
    for i in 0..count {
        let o = pe + 24 + optional + 40 * i;
        let name = String::from_utf8_lossy(b.get(o..o + 8)?).trim_end_matches('\0').to_string();
        let (size, ptr) = (u32_at(b, o + 16)? as usize, u32_at(b, o + 20)? as usize);
        let end = ptr.checked_add(size)?.min(b.len());
        out.push(Section { name, raw: ptr.min(end)..end });
    }
    Some(out)
}

/// Offsets of `pat` in `data` at multiples of `align`.
fn find_aligned(data: &[u8], pat: &[u8], align: usize) -> Vec<usize> {
    (0..data.len().saturating_sub(pat.len() - 1)).step_by(align).filter(|&i| &data[i..i + pat.len()] == pat).collect()
}

/// Shannon entropy in bits per byte (an encrypted code section is close to 8).
fn entropy(data: &[u8]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let mut n = [0u64; 256];
    data.iter().for_each(|&x| n[x as usize] += 1);
    let len = data.len() as f64;
    n.iter().filter(|&&c| c > 0).map(|&c| c as f64 / len).map(|p| -p * p.log2()).sum()
}

struct Outcome {
    group: &'static str,
    name: &'static str,
    hits: usize,
    note: &'static str,
}

fn probe_image(b: &[u8]) -> Result<(Vec<Outcome>, Option<f64>), String> {
    let secs = sections(b).ok_or("not a PE image")?;
    let rdata = secs.iter().find(|s| s.name == ".rdata").ok_or("no .rdata section")?;
    let data = &b[rdata.raw.clone()];
    let text_entropy = secs.iter().find(|s| s.name == ".text").map(|s| entropy(&b[s.raw.clone()]));
    let outcomes = probes()
        .into_iter()
        .map(|p| {
            let hits = find_aligned(data, &p.pattern, p.align).len();
            Outcome { group: p.group, name: p.name, hits, note: p.note }
        })
        .collect();
    Ok((outcomes, text_entropy))
}

fn main() -> ExitCode {
    let path = std::env::args().nth(1).unwrap_or_else(|| DEFAULT_EXE.to_string());
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            return ExitCode::from(2);
        }
    };
    println!("exe-constants-probe: {path} ({} bytes; nothing is written or sent)", bytes.len());
    match probe_image(&bytes) {
        Err(e) => println!("WARNING: {e}; no constant could be checked"),
        Ok((outcomes, text_entropy)) => {
            if let Some(h) = text_entropy {
                let state = if h > 7.9 { "encrypted on disk (code immediates not checkable)" } else { "readable" };
                println!("code section entropy {h:.3} bits/byte: {state}");
            }
            for o in &outcomes {
                let found = if o.hits > 0 { "FOUND" } else { "NOT FOUND" };
                println!("[{}] {}: {found} ({} aligned hits) - {}", o.group, o.name, o.hits, o.note);
            }
            let missing: Vec<_> = outcomes.iter().filter(|o| o.hits == 0).map(|o| o.name).collect();
            if missing.is_empty() {
                println!("summary: every probed constant is present; this does not prove the code still uses them");
            } else {
                println!("summary: WARNING, not present as expected: {}; review the carried constants", missing.join("; "));
            }
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal PE image: one `.rdata` section holding `rdata`.
    fn image(rdata: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 0x200];
        b[0..2].copy_from_slice(b"MZ");
        b[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        b[0x40..0x44].copy_from_slice(b"PE\0\0");
        b[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        b[0x54..0x56].copy_from_slice(&0u16.to_le_bytes());
        let s = 0x40 + 24;
        b[s..s + 6].copy_from_slice(b".rdata");
        b[s + 16..s + 20].copy_from_slice(&(rdata.len() as u32).to_le_bytes());
        b[s + 20..s + 24].copy_from_slice(&0x200u32.to_le_bytes());
        b.extend_from_slice(rdata);
        b
    }

    #[test]
    fn finds_the_constants_and_reports_missing_ones() {
        // A float pool containing 0.0015625, 0.18, 2.0, 10.0, 65.0, then the 16-byte LOD
        // vector at a 16-aligned offset.
        let pool: Vec<f32> = vec![1e-4, 2e-4, 3e-4, 4e-4, 0.0015625, 0.002, 0.003, 0.004, 0.005, 0.1, 0.18, 0.2, 0.3, 0.4, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 10.0, 11.0, 12.0, 13.0, 20.0, 65.0, 66.0, 67.0, 68.0, 69.0];
        let mut rdata = f32s(&pool);
        while rdata.len() % 16 != 0 {
            rdata.push(0xff);
        }
        rdata.extend(f32s(&[0.0, 16.0, 0.0, 0.0]));
        let (out, text) = probe_image(&image(&rdata)).unwrap();
        assert!(text.is_none());
        for o in &out {
            assert_eq!(o.hits, 1, "{}", o.name);
        }
        // Without the bloom literal the probe reports it missing (and still succeeds).
        let mut changed = rdata.clone();
        changed[16..20].copy_from_slice(&0.0016f32.to_le_bytes());
        let (out, _) = probe_image(&image(&changed)).unwrap();
        assert_eq!(out.iter().find(|o| o.group == "bloom").unwrap().hits, 0);
    }

    #[test]
    fn refuses_non_pe_without_panicking() {
        assert!(probe_image(b"not an executable").is_err());
        assert!(probe_image(&[]).is_err());
    }

    /// Against an installed program: `D2R_EXE=<path> cargo test ... -- --ignored`.
    #[test]
    #[ignore = "needs D2R_EXE: path of an installed D2R.exe"]
    fn installed_program_contains_the_carried_constants() {
        let path = std::env::var("D2R_EXE").expect("D2R_EXE");
        let (out, text) = probe_image(&std::fs::read(path).unwrap()).unwrap();
        eprintln!("code entropy {text:?}");
        for o in &out {
            eprintln!("{}: {} hits", o.name, o.hits);
            assert!(o.hits > 0, "{}", o.name);
        }
    }
}
