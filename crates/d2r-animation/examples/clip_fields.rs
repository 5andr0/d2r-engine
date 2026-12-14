//! The timing fields of installed Granny animations (NET.client-walk-run-anim). For each animation
//! whose name contains one of the patterns: every scalar member of the animation record (Duration, TimeStep,
//! Oversampling, ...), and the knot spacing of the curves (the most common gap between knots).
//! Usage: clip_fields <file> <pattern>...
use d2r_animation::decode::{animation_names, read_animation};
use d2r_assets::gr2::Reader;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let mut r = Reader::new(&bytes).unwrap();
    let root = r.root();
    let f = r.find(root, "Animations").unwrap();
    let nodes = r.array(f).unwrap();
    let names = animation_names(&mut r).unwrap();
    for (node, n) in nodes.into_iter().zip(&names) {
        if !a[2..].iter().any(|p| n.contains(p.as_str())) {
            continue;
        }
        let mut fields = Vec::new();
        for m in r.members(node).unwrap() {
            if m.array == 0 && matches!(m.kind, 10 | 13 | 14 | 15 | 16 | 17 | 18 | 19 | 20 | 21 | 22) {
                if let Ok(fld) = r.find(node, &m.name) {
                    let v = r.number(fld.clone(), 0).map(|v| format!("{v}")).or_else(|_| r.int(fld.data).map(|v| format!("{v}"))).unwrap_or_else(|e| format!("? {e}"));
                    fields.push(format!("{}(kind {})={v}", m.name, m.kind));
                }
            } else {
                fields.push(format!("{}(kind {})", m.name, m.kind));
            }
        }
        let c = read_animation(&mut r, n).unwrap();
        let mut gaps = std::collections::BTreeMap::<i64, usize>::new();
        let mut knots = 0usize;
        for t in &c.tracks {
            for cv in [&t.orientation, &t.position] {
                knots = knots.max(cv.times.len());
                for w in cv.times.windows(2) {
                    *gaps.entry(((w[1] - w[0]) * 1e5).round() as i64).or_default() += 1;
                }
            }
        }
        let top: Vec<String> = { let mut g: Vec<_> = gaps.into_iter().collect(); g.sort_by_key(|x| std::cmp::Reverse(x.1)); g.into_iter().take(3).map(|(k, n)| format!("{:.5} s x{n}", k as f64 / 1e5)).collect() };
        println!("{n}: duration {:.5} s, time_step {:.5} s ({:.2} Hz) | members {} | max knots {knots} | knot gaps {top:?}", c.duration, c.time_step, 1. / c.time_step, fields.join(", "));
    }
}
