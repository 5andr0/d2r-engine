//! ORDER-2 CPU test stand-in (development only, not shipped): a "translator" that writes
//! some stderr lines and crashes, so the viewer's failure block can be checked.
fn main() {
    for i in 1..=15 {
        eprintln!("crash1177 stderr line {i}");
    }
    std::process::abort();
}
