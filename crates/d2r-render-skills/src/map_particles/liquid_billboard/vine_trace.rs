//! D2R_LIQUID_VINE_TRACE=1 traces the live vine death billboards. Each matching
//! cast in each receiver update gets a process-wide serial shared by its renderers.
//! Encoding ends at draw_indexed. Queue submission and pixels are outside this receiver.
use super::super::liquid_billboard::LiquidDrawCounts;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const PROGRAM: &str =
    "data/hd/vfx/particles/missiles/expansion_pod_death_1/vfx_vine_beast_death.particles";
const LIMIT: u64 = 8192;

pub(super) fn begin(key: &str) -> Option<u64> {
    static ON: OnceLock<bool> = OnceLock::new();
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let enabled =
        *ON.get_or_init(|| std::env::var("D2R_LIQUID_VINE_TRACE").is_ok_and(|v| v == "1"));
    next_serial(enabled, key, &SERIAL)
}

fn next_serial(enabled: bool, key: &str, serial: &AtomicU64) -> Option<u64> {
    (enabled && key.eq_ignore_ascii_case(PROGRAM)).then(|| serial.fetch_add(1, Relaxed) + 1)
}

// Reserve one extra line to make truncation explicit, even with multiple receivers.
fn reserve(lines: &AtomicU64) -> Option<u64> {
    lines
        .try_update(Relaxed, Relaxed, |n| (n <= LIMIT).then_some(n + 1))
        .ok()
}

#[derive(Clone, Copy)]
pub(super) struct Trace {
    pub serial: u64,
    pub rows: usize,
}

#[derive(Default)]
pub(super) struct Totals {
    draws: usize,
    quads: usize,
    indices: usize,
}

impl Totals {
    pub fn add(&mut self, counts: LiquidDrawCounts) {
        self.draws += 1;
        self.quads += counts.quads as usize;
        self.indices += counts.indices as usize;
    }
}

pub(super) enum Stage {
    Refused,
    Empty,
    MissingLight,
    Prepared(usize),
    Encoded(usize, Totals),
}

impl Trace {
    pub fn log(self, at: (usize, usize), stage: Stage) {
        static LINES: AtomicU64 = AtomicU64::new(0);
        match reserve(&LINES) {
            Some(LIMIT) => println!("906 liquid_vine truncated limit={LIMIT}"),
            Some(_) => println!("{}", self.line(at, stage)),
            None => {}
        }
    }

    fn line(self, (layer, renderer): (usize, usize), stage: Stage) -> String {
        let (stage, reason, packets, counts) = match stage {
            Stage::Refused => ("skipped", "refused", 0, Totals::default()),
            Stage::Empty => ("skipped", "empty", 0, Totals::default()),
            Stage::MissingLight => ("skipped", "missing_light", 0, Totals::default()),
            Stage::Prepared(n) => ("prepared", "none", n, Totals::default()),
            Stage::Encoded(n, counts) => ("encoded", "none", n, counts),
        };
        let Self { serial, rows } = self;
        let Totals {
            draws,
            quads,
            indices,
        } = counts;
        format!(
            "906 liquid_vine serial={serial} program={PROGRAM} layer={layer} renderer={renderer} \
             stage={stage} reason={reason} rows={rows} packets={packets} draws={draws} quads={quads} indices={indices}"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_enabled_vine_occurrences_take_serials_and_truncation_is_unique() {
        let serial = AtomicU64::new(0);
        assert_eq!(next_serial(false, PROGRAM, &serial), None);
        assert_eq!(
            next_serial(true, "vfx_vine_beast_death.particles", &serial),
            None
        );
        assert_eq!(next_serial(true, PROGRAM, &serial), Some(1));
        assert_eq!(next_serial(true, &PROGRAM.to_uppercase(), &serial), Some(2));
        let lines = AtomicU64::new(LIMIT - 1);
        assert_eq!(reserve(&lines), Some(LIMIT - 1));
        assert_eq!(reserve(&lines), Some(LIMIT));
        assert_eq!(reserve(&lines), None);
    }

    #[test]
    fn skips_and_preparation_cannot_report_draws() {
        for (layer, rows, stage, expected) in [
            (
                8,
                0,
                Stage::Refused,
                "skipped reason=refused rows=0 packets=0",
            ),
            (
                9,
                7,
                Stage::MissingLight,
                "skipped reason=missing_light rows=7 packets=0",
            ),
            (13, 0, Stage::Empty, "skipped reason=empty rows=0 packets=0"),
            (
                8,
                65,
                Stage::Prepared(2),
                "prepared reason=none rows=65 packets=2",
            ),
        ] {
            let line = Trace { serial: 3, rows }.line((layer, 0), stage);
            assert_eq!(
                line,
                format!(
                    "906 liquid_vine serial=3 program={PROGRAM} layer={layer} renderer=0 stage={expected} draws=0 quads=0 indices=0"
                )
            );
        }
    }

    #[test]
    fn encoding_reports_returned_counts_independently_of_prepared_counts() {
        let mut totals = Totals::default();
        totals.add(LiquidDrawCounts {
            quads: 64,
            indices: 384,
        });
        totals.add(LiquidDrawCounts {
            quads: 1,
            indices: 6,
        });
        let line = Trace {
            serial: 4,
            rows: 130,
        }
        .line((9, 0), Stage::Encoded(3, totals));
        assert!(line.ends_with("layer=9 renderer=0 stage=encoded reason=none rows=130 packets=3 draws=2 quads=65 indices=390"));
    }
}
