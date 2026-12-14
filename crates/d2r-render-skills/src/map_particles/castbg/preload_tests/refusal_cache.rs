//! Exercise the real prepared lookup without converting any game assets.
use super::{CastSorc, PreloadCatalogue};
use crate::map_monster_missile::plan_key;
use crate::map_particles::cast::admitted;
use d2r_assets::prepared::{Cache, ExtractedRoots, Inputs, Mode, Outputs, Preparer};
use serde_json::json;
use std::path::PathBuf;

const REPORT: &str = "cast-report.json";

struct Report<'a> {
    cast: &'a CastSorc,
    legacy: Option<String>,
    rows: serde_json::Value,
}

impl Preparer for Report<'_> {
    fn kind(&self) -> String {
        self.cast.kind()
    }

    fn version(&self) -> u32 {
        self.cast.version()
    }

    fn params(&self) -> Vec<u8> {
        match &self.legacy {
            Some(legacy) => legacy.as_bytes().to_vec(),
            None => self.cast.params(),
        }
    }

    fn prepare(&self, _: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        // Keep the tiny fixture on disk like a streamed cast entry.
        out.put_streamed(REPORT, self.rows.to_string().into_bytes())
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn native_preload_rejects_stale_refusals_then_reuses_the_current_report() {
    let path = std::env::temp_dir().join(format!(
        "castbg-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&path).unwrap();
    let scratch = Scratch(path);
    // Each probe needs a fresh handle. A handle memoizes by kind alone.
    let open = || Cache::open(&scratch.0, Mode::On).unwrap();
    let source = ExtractedRoots(Vec::new());
    let native = PreloadCatalogue { native: true };
    let cast = CastSorc(admitted());
    let params = String::from_utf8(native.run(|| cast.params())).unwrap();
    let cached = |p: &dyn Preparer| {
        native
            .run(|| open().cached(p, &source).unwrap())
            .map(|hit| {
                assert!(!hit.converted);
                std::fs::read(hit.dir.join(REPORT)).unwrap()
            })
    };

    // Vary one revision at a time, keeping all other plan switches fixed.
    let stale = |token: &str, old: &str, row: serde_json::Value| {
        let previous = Report {
            cast: &cast,
            legacy: Some(params.replacen(token, old, 1)),
            rows: json!([row]),
        };
        assert_ne!(previous.params(), params.as_bytes(), "{token}");
        assert!(open().ensure(&previous, &source).unwrap().converted);
        assert_eq!(
            cached(&previous).unwrap(),
            previous.rows.to_string().into_bytes()
        );
        assert!(cached(&cast).is_none(), "{token}");
    };
    stale(
        " revealed-miasma705-v2",
        " revealed-miasma",
        json!({"skill": plan_key(705), "refused": "old cloud plan"}),
    );
    if crate::classfx::on() {
        stale(
            " psychic-ward-overlay-v2",
            "",
            json!({"skill": 387, "source": "fixture/ward", "refused": "old Ward program"}),
        );
    } else {
        assert!(!params.contains(" psychic-ward-overlay-v2"));
    }

    // Only the report is synthetic. Use the actual cast preparer for lookup.
    let current = Report {
        cast: &cast,
        legacy: None,
        rows: json!([]),
    };
    let ensure = || native.run(|| open().ensure(&current, &source).unwrap().converted);
    std::thread::scope(|scope| assert!(scope.spawn(&ensure).join().unwrap()));
    assert_eq!(cached(&cast).unwrap(), b"[]");
    assert!(!ensure());
}
