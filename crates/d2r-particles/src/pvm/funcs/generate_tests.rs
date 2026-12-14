use super::*;

#[test]
#[ignore = "requires a generation count JSON capture (PVM_GENERATE_COUNT_CAPTURE)"]
fn generate_six_retained_original_count_vectors_as_data() {
    let bytes = crate::test_inputs::capture("PVM_GENERATE_COUNT_CAPTURE");
    assert_eq!(
        bytes.sha256_hex(),
        "880784a5bf0693fa669518a3dac5202565a35db0bffb1caee0cb073ffa7ecef5"
    );
    let data: serde_json::Value = serde_json::from_slice(bytes.bytes()).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for case in data["cases"].as_array().unwrap() {
        if case["comparisonMaskFixture"] != "0x7f800000" {
            continue;
        }
        for lane in case["laneValues"].as_array().unwrap() {
            let c = lane["fraction"].as_f64().unwrap() as f32;
            let a = lane["delta"].as_f64().unwrap() as f32;
            let p = lane["period"].as_f64().unwrap() as f32;
            if !seen.insert([c.to_bits(), a.to_bits(), p.to_bits()]) {
                continue;
            }
            let (n, remainder) = count(c, a, p).unwrap();
            assert_eq!(n, u32::try_from(lane["emitted"].as_u64().unwrap()).unwrap());
            assert_eq!(
                remainder.to_bits(),
                (lane["remainder"].as_f64().unwrap() as f32).to_bits()
            );
            println!(
                "SOURCE retained DATA c={c} amount={a} period={p} emitted={n} residualBits={:08x}",
                remainder.to_bits()
            );
            if seen.len() == 6 {
                return;
            }
        }
    }
    panic!("six distinct retained source vectors missing");
}

#[test]
fn generate_bare_count_and_owned_compressed_chunks() {
    assert_eq!(count(0.25, 0.5, 0.2).unwrap(), (2, 0.75));
    assert_eq!(count(0., -1., 0.2).unwrap(), (0, 0.));
    assert_eq!(sanitize(f32::INFINITY).to_bits(), 0);
    assert_eq!(sanitize(f32::NAN).to_bits(), 0);
    assert_eq!(sanitize(-0.).to_bits(), 0x80000000);
    let rows = [
        BareRow {
            carry: 0.,
            amount: 300.,
            period: 1.,
            start: 2.,
            end: 5.,
            count: 300,
        },
        BareRow {
            carry: 0.,
            amount: 0.,
            period: 1.,
            start: 8.,
            end: 9.,
            count: 0,
        },
        BareRow {
            carry: 0.5,
            amount: 0.5,
            period: 1.,
            start: 10.,
            end: 20.,
            count: 1,
        },
    ];
    let (words, tasks) = compressed(&rows, 301).unwrap();
    assert_eq!(&words[..4], &[3, 0, 301, 1]);
    assert_eq!(
        tasks.iter().map(|t| t.times.len()).collect::<Vec<_>>(),
        [256, 45]
    );
    assert_eq!(tasks[1].lanes[44], 2);
    assert_eq!(tasks[1].times[44].to_bits(), 20f32.to_bits());
    // Reconstruct the second task's first fraction from its skip. The rounded
    // accumulator from the preceding task must not carry over.
    let f = (256f32 * (1f32 / 300f32)) + (1f32 / 300f32);
    assert_eq!(tasks[1].fractions[0].to_bits(), f.to_bits());
    assert_eq!(
        tasks[1].times[0].to_bits(),
        ((5f32 - 2f32) * f + 2f32).to_bits()
    );
    assert!(compressed(&rows, 302).is_err());
    assert!(count(0., f32::MAX, 0.2).is_err());
    println!(
        "GENERATE count/carry, 301 events across owned256/45 task chunks, skip rounding and trailing zero lane preserved"
    );
}

#[test]
fn generate_direct_cache_padding_zero_count_and_negative_fraction() {
    let (words, tasks) = direct(Vec::new()).unwrap();
    assert_eq!(words, [0, 0, 0, 0]);
    assert!(tasks.is_empty());
    let row = BareRow {
        carry: 1.5,
        amount: 2.,
        period: 1.,
        start: 2.,
        end: 4.,
        count: 3,
    };
    let entries = expand(row, 0, 3, 7).unwrap();
    assert_eq!(entries[0].fraction, -0.25); // source has no lower clamp
    let (words, tasks) = direct(entries).unwrap();
    assert_eq!(&words[..4], &[3, 0, 3, 0]);
    assert_eq!(words.len(), 16);
    assert_eq!(words[7], 0);
    assert_eq!(words[11], 0);
    assert_eq!(words[15], 0);
    assert_eq!(tasks[0].times[0], 1.5);
    assert!(expand(BareRow { period: 0., ..row }, 0, 1, 0).is_err());
    println!(
        "GENERATE direct cache actual16B empty header; padded logical arrays; negative fraction retained"
    );
}
