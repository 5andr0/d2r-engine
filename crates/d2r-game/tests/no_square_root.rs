//! The user's efficiency rule for the AUTHORED exp-orb mechanic: no square
//! roots anywhere in the gameplay sources; distances compare squared values.

#[test]
fn gameplay_sources_take_no_square_roots() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![dir];
    let mut checked = 0;
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.extension().and_then(|x| x.to_str()) != Some("rs") {
                continue;
            }
            let src = std::fs::read_to_string(&p).unwrap();
            for banned in [
                "sqrt",
                "hypot",
                ".length(",
                ".distance(",
                "powf(0.5",
                "rsqrt",
                "normalize(",
            ] {
                assert!(!src.contains(banned), "{} contains `{banned}`", p.display());
            }
            checked += 1;
        }
    }
    assert!(checked >= 6, "checked {checked} files");
}
