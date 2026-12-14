//! How much of a texture read is the full-output CKey MD5.
//! Usage: `casc_md5_share <max MiB> <pattern> [<pattern> ...]` (D2R_GAME_FILES as for the client).
//! Reads the matching files once on one thread (timed), then hashes the decoded bytes again with the same MD5
//! the BLTE decode uses (timed), so the second figure is the share of the read that the output MD5 costs.
fn main() {
    let mut args = std::env::args().skip(1);
    let max_mib: u64 = args.next().and_then(|v| v.parse().ok()).unwrap_or(300);
    let pats: Vec<String> = args.map(|p| p.to_ascii_lowercase()).collect();
    let gf = d2r_assets::gamefiles::require();
    let mut paths: Vec<String> = gf.paths().filter(|p| { let l = p.to_ascii_lowercase(); pats.iter().all(|q| l.contains(q.as_str())) }).map(|p| p.to_string()).collect();
    paths.sort();
    let _ = paths.first().map(|p| gf.read(p));
    let mut kept = Vec::new();
    let mut total = 0u64;
    let t = std::time::Instant::now();
    for p in paths.iter().skip(1) {
        if total >= max_mib << 20 { break; }
        if let Ok(b) = gf.read(p) { total += b.len() as u64; kept.push(b); }
    }
    let read_s = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    let mut x = 0u8;
    for b in &kept { x ^= md5_like_blte(b)[0]; }
    let md5_s = t.elapsed().as_secs_f64();
    let mib = total as f64 / 1048576.;
    println!("MD5SHARE files {} {mib:.1} MiB: read {read_s:.3} s ({:.0} MiB/s), output MD5 {md5_s:.3} s ({:.0} MiB/s) = {:.0} % of the read [{x}]",
        kept.len(), mib / read_s, mib / md5_s, 100. * md5_s / read_s);
}

fn md5_like_blte(b: &[u8]) -> [u8; 16] {
    use md5::Digest;
    md5::Md5::digest(b).into()
}
