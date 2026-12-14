use super::*;

fn read_tables() -> (Tsv, Tsv, Tsv) {
    let mut c = d2r_assets::casc::CascSource::locate().unwrap_or_else(|e| panic!("the installed game: {}", e.0));
    let mut t = |p: &str| Tsv::parse(&c.read_raw(p).unwrap_or_else(|e| panic!("{p}: {}", e.0)));
    (t("data/global/excel/monstats.txt"), t("data/global/excel/superuniques.txt"), t("data/global/excel/monsounds.txt"))
}

/// The pre-action rule (STATIC): eligible units taunt once, below 20, at a player.
#[test]
fn taunt_rule() {
    assert!(taunt_eligible(MonClass::SuperUnique, false, 45));
    assert!(taunt_eligible(MonClass::Unique, false, 19));
    assert!(taunt_eligible(MonClass::Normal, true, 156));
    assert!(taunt_eligible(MonClass::Normal, false, SUMMONER_HC_IDX));
    assert!(!taunt_eligible(MonClass::Champion, false, 19));
    assert!(!taunt_eligible(MonClass::Minion, false, 19));
    assert!(!taunt_eligible(MonClass::Normal, false, 19));
    assert!(taunt_due(true, true, 19, false));
    assert!(!taunt_due(true, true, 20, false), "strictly below 20");
    assert!(!taunt_due(true, true, 5, true), "once per AI control");
    assert!(!taunt_due(true, false, 5, false), "player targets only");
    assert!(!taunt_due(false, true, 5, false));
    assert_eq!((TAUNT_EVENT, FLEE_EVENT, TAUNT_IDLE_FRAMES, FLEE_CHANCE, FLEE_GLOBAL_GAP), (17, 18, 20, 20, 4));
}

/// The Act 1 audit on the installed tables: four bosses taunt (Andariel, Blood Raven, The Countess,
/// The Smith); Griswold, Bishibosh and Corpsefire are eligible but their rows set no Taunt; the base
/// kinds are not eligible.
#[test]
fn act1_taunt_audit() {
    let (ms, su, snd) = read_tables();
    let lines = act1_taunts(&ms, &su, &snd).unwrap();
    for l in &lines {
        eprintln!("boss {} row {} eligible {} taunt {:?}", l.name, l.row, l.eligible, l.taunt);
    }
    let got: Vec<_> = lines.iter().map(|l| (l.name, l.row.as_str(), l.eligible, l.taunt.as_deref())).collect();
    assert_eq!(
        got,
        [
            ("Bishibosh", "fallenshaman", true, None),
            ("Corpsefire", "zombie", true, None),
            ("Blood Raven", "bloodraven", true, Some("monster_bloodraven_taunt_1")),
            ("Griswold", "zombie", true, None),
            ("The Smith", "smith", true, Some("monster_smith_taunt_2")),
            ("The Countess", "countess", true, Some("monster_countess_taunt_1")),
            ("Andariel", "andariel", true, Some("monster_andariel_taunt_1")),
            ("Fallen", "fallen", false, None),
            ("Fallen Shaman", "fallenshaman", false, None),
            ("Quill Rat", "quillrat", false, None),
        ]
    );
}
