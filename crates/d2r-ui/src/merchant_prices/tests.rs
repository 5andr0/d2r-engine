//! Synthetic fixtures (authored rows and values, not game data). Each expected price is worked by hand from the
//! D2MOO lines named in the module note; the arithmetic is in the comments.

use super::*;

const ITEMTYPES_TXT: &str = "ItemType\tCode\tEquiv1\tEquiv2\tRepair\tQuiver\tThrowable\tStaffMods\tClass
Any Armor\tarmo\t\t\t0\t\t0\t\t
Armor\ttors\tarmo\t\t1\t\t0\t\t
Weapon\tweap\t\t\t0\t\t0\t\t
Sword\tswor\tweap\t\t1\t\t0\t\t
Bow Quiver\tbowq\tmisc\t\t0\tbow\t0\t\t
Miscellaneous\tmisc\t\t\t0\t\t0\t\t
Throwing Knife\ttkni\tweap\t\t1\t\t1\t\t
Staff\tstaf\tweap\t\t1\t\t0\tsor\t
Amazon Bow\tabow\tweap\t\t1\t\t0\t\tama
Ring\tring\tmisc\t\t0\t\t0\t\t
Book\tbook\tmisc\t\t0\t\t0\t\t
Body Part\tbody\tmisc\t\t0\t\t0\t\t
Gem\tgem\tmisc\t\t0\t\t0\t\t
";
const WEAPONS_TXT: &str = "name\ttype\ttype2\tcode\tdurability\tnodurability\tlevel\tcost\tgamble cost\tnormcode\tubercode\tultracode\tstackable\tminstack\tmaxstack
Sword\tswor\t\twpn\t30\t0\t10\t1000\t0\twpn\twp2\twp3\t0\t0\t0
Sword2\tswor\t\twp2\t30\t0\t30\t3000\t0\twpn\twp2\twp3\t0\t0\t0
Sword3\tswor\t\twp3\t30\t0\t50\t9000\t0\twpn\twp2\twp3\t0\t0\t0
Expansion
Big\tswor\t\tbig\t30\t0\t1\t70000\t0\t\t\t\t0\t0\t0
Knife\ttkni\t\ttkf\t0\t1\t1\t300\t0\t\t\t\t1\t30\t60
Staff\tstaf\t\tstf\t20\t0\t1\t500\t0\t\t\t\t0\t0\t0
Bow\tabow\t\tabw\t20\t0\t1\t1000\t0\t\t\t\t0\t0\t0
";
const ARMOR_TXT: &str = "name\tminac\tmaxac\tdurability\tnodurability\tlevel\tcost\tgamble cost\tcode\tnormcode\tubercode\tultracode\tstackable\tminstack\tmaxstack\ttype\ttype2
Coat\t10\t20\t40\t0\t1\t600\t0\tarm\t\t\t\t0\t0\t0\ttors\t
";
const MISC_TXT: &str = "name\tlevel\tnodurability\tcost\tgamble cost\tcode\ttype\ttype2\tstackable\tminstack\tmaxstack
Arrows\t1\t1\t100\t0\taqv\tbowq\t\t1\t250\t500
Ring\t1\t1\t1000\t2500\trin\tring\t\t0\t0\t0
Tome\t1\t1\t150\t0\ttbk\tbook\t\t1\t1\t20
Heart\t1\t1\t25\t0\thrt\tbody\t\t0\t0\t0
Gem\t1\t1\t200\t0\tgcv\tgem\t\t0\t0\t0
";
// Record 0 is blank, the Expansion row is no record: wire 2 = Sturdy, wire 3 = Big.
const PREFIX_TXT: &str = "Name\tmultiply\tadd\n\t0\t0\nSturdy\t2048\t100\nExpansion\nBig\t2048\t0\n";
const SUFFIX_TXT: &str = "Name\tmultiply\tadd\nof Health\t1024\t50\n";
const AUTOMAGIC_TXT: &str = "Name\tmultiply\tadd\nFletcher's\t512\t10\n";
const UNIQUE_TXT: &str = "index\t*ID\tcost mult\tcost add\nArmor\t\t\t\nGnasher\t0\t2048\t5000\n";
const SET_TXT: &str = "index\t*ID\tcost mult\tcost add\nCiverb\t0\t1024\t200\n";
const SKILLS_TXT: &str = "skill\t*Id\treqlevel\tcost mult\tcost add\nFire Bolt\t36\t1\t256\t1000\nTeleport\t54\t18\t256\t1000\n";
const ISC_TXT: &str = "Stat\t*ID\tEncode\tAdd\tMultiply
tohit\t19\t\t10\t256
item_singleskill\t107\t1\t181\t256
item_indesctructible\t152\t\t\t
item_charged_skill\t204\t3\t401\t256
item_replenish_durability\t252\t\t\t
item_replenish_quantity\t253\t\t\t
item_extra_stack\t254\t\t\t
item_hp_bytime\t270\t4\t\t0
";
const BOOKS_TXT: &str = "Name\tCostPerCharge\nTome of Town Portal\t50\nTome of Identify\t40\n";
const MONSTATS_TXT: &str = "Id\tLevel\tLevel(N)\tLevel(H)\nskeleton\t2\t40\t70\ntester\t1\t1\t1\n";
const NPC_TXT: &str = "npc\tbuy mult\tsell mult\trep mult\tquestflag A\tquestbuymult A\tquestsellmult A\tquestrepmult A\tquestflag B\tquestbuymult B\tquestsellmult B\tquestrepmult B\tquestflag C\tquestbuymult C\tquestsellmult C\tquestrepmult C\tmax buy\tmax buy (N)\tmax buy (H)
tester\t512\t1024\t128\t4\t1024\t922\t1024\t\t\t\t\t\t\t\t\t5000\t30000\t35000
";

fn files() -> Vec<(&'static str, String)> {
    vec![
        (ITEMTYPES, ITEMTYPES_TXT.into()),
        (WEAPONS, WEAPONS_TXT.into()),
        (ARMOR, ARMOR_TXT.into()),
        (MISC, MISC_TXT.into()),
        (MAGICPREFIX, PREFIX_TXT.into()),
        (MAGICSUFFIX, SUFFIX_TXT.into()),
        (AUTOMAGIC, AUTOMAGIC_TXT.into()),
        (UNIQUEITEMS, UNIQUE_TXT.into()),
        (SETITEMS, SET_TXT.into()),
        (SKILLS, SKILLS_TXT.into()),
        (ITEMSTATCOST, ISC_TXT.into()),
        (BOOKS, BOOKS_TXT.into()),
        (MONSTATS, MONSTATS_TXT.into()),
        (NPC, NPC_TXT.into()),
    ]
}

fn reader(files: Vec<(&'static str, String)>) -> impl Fn(&str) -> Result<Vec<u8>, String> {
    move |p: &str| files.iter().find(|(k, _)| *k == p).map(|(_, v)| v.as_bytes().to_vec()).ok_or_else(|| "not found".to_owned())
}

fn tables() -> PriceTables {
    PriceTables::load(reader(files())).unwrap()
}

const NONE: &[PriceStat] = &[];
const EMPTY: &[&str] = &[];

/// An identified normal-quality item at full durability, no stats, no sockets.
fn item(code: &'static str) -> PriceItem<'static> {
    PriceItem { code, identified: true, quality: Some(2), durability: Some((30, 30)), socket_fillers: Some(EMPTY), stats: Some(NONE), ..Default::default() }
}

fn not_done(_: u16) -> Option<bool> {
    Some(false)
}
fn done(_: u16) -> Option<bool> {
    Some(true)
}
fn unknown(_: u16) -> Option<bool> {
    None
}

/// The tester store (monstats record 1), normal difficulty, level 40, no reduced prices, quest A not rewarded.
fn ctx() -> PriceContext<'static> {
    PriceContext { npc_class: 1, difficulty: 0, player_level: Some(40), reduced_prices: Some(0), quest_reward: &not_done }
}

fn gold(t: &PriceTables, i: &PriceItem, c: &PriceContext, tx: Transaction) -> Result<u32, Unsupported> {
    t.price(i, c, tx).map(|p| {
        assert_eq!(p.transaction, tx);
        p.gold
    })
}

fn stat(id: u16, param: u32, value: i64) -> PriceStat {
    PriceStat { id, param, value }
}

#[test]
fn plain_weapon_store_multipliers_quests_and_reduced_prices() {
    let t = tables();
    let w = item("wpn");
    // sell mult 1024: 1000 * 1024 / 1024; buy mult 512: 1000 * 512 / 1024
    assert_eq!(gold(&t, &w, &ctx(), Transaction::Buy), Ok(1000));
    assert_eq!(gold(&t, &w, &ctx(), Transaction::Sell), Ok(500));
    // quest A rewarded: questsellmult 922: 1000 * 922 / 1024 = 900; questbuymult 1024 keeps 500
    let quest = PriceContext { quest_reward: &done, ..ctx() };
    assert_eq!(gold(&t, &w, &quest, Transaction::Buy), Ok(900));
    assert_eq!(gold(&t, &w, &quest, Transaction::Sell), Ok(500));
    // reduced prices: 1000 - 1000 * 10 / 100; capped at 99: 1000 - 990
    assert_eq!(gold(&t, &w, &PriceContext { reduced_prices: Some(10), ..ctx() }, Transaction::Buy), Ok(900));
    assert_eq!(gold(&t, &w, &PriceContext { reduced_prices: Some(150), ..ctx() }, Transaction::Buy), Ok(10));
    assert_eq!(gold(&t, &w, &PriceContext { reduced_prices: None, ..ctx() }, Transaction::Sell), Ok(500), "sell does not read it");
    assert_eq!(gold(&t, &w, &PriceContext { reduced_prices: None, ..ctx() }, Transaction::Buy), Err(Unsupported::Missing("reduced prices")));
    assert_eq!(gold(&t, &w, &PriceContext { quest_reward: &unknown, ..ctx() }, Transaction::Buy), Err(Unsupported::Missing("quest record")));
    assert_eq!(gold(&t, &w, &PriceContext { npc_class: 0, ..ctx() }, Transaction::Buy), Err(Unsupported::NoNpcRow(0)), "skeleton has no npc.txt row");
    assert_eq!(gold(&t, &item("nope"), &ctx(), Transaction::Buy), Err(Unsupported::NoItemRow("nope".into())));
}

#[test]
fn repair_takes_the_missing_durability_share() {
    let t = tables();
    let worn = PriceItem { durability: Some((10, 30)), ..item("wpn") };
    // 1000 * (30 - 10) / 30 = 666; rep mult 128: 666 * 128 / 1024 = 83
    assert_eq!(gold(&t, &worn, &ctx(), Transaction::Repair), Ok(83));
    // replenishing durability repairs to max - 1: 1000 * 29 / 30 = 966; 966 * 128 / 1024 = 120
    let replenish = [stat(252, 0, 1)];
    assert_eq!(gold(&t, &PriceItem { stats: Some(&replenish), ..worn.clone() }, &ctx(), Transaction::Repair), Ok(120));
    assert_eq!(gold(&t, &item("wpn"), &ctx(), Transaction::Repair), Ok(1), "full durability: 0, at least 1");
    assert_eq!(gold(&t, &PriceItem { identified: false, ..worn.clone() }, &ctx(), Transaction::Repair), Ok(0), "not repairable");
    assert_eq!(gold(&t, &PriceItem { ethereal: true, ..worn.clone() }, &ctx(), Transaction::Repair), Ok(0), "not repairable");
    let indestructible = [stat(152, 0, 1)];
    assert_eq!(gold(&t, &PriceItem { stats: Some(&indestructible), ..worn.clone() }, &ctx(), Transaction::Repair), Ok(0));
    assert_eq!(gold(&t, &PriceItem { stats: None, ..worn.clone() }, &ctx(), Transaction::Repair), Err(Unsupported::Missing("stats")));
    assert_eq!(gold(&t, &PriceItem { durability: None, ..worn }, &ctx(), Transaction::Repair), Err(Unsupported::Missing("durability")));
}

#[test]
fn armor_class_scales_the_base_cost() {
    let t = tables();
    // 15 * 600 / 20
    assert_eq!(gold(&t, &PriceItem { armor_class: Some(15), ..item("arm") }, &ctx(), Transaction::Buy), Ok(450));
    assert_eq!(gold(&t, &item("arm"), &ctx(), Transaction::Buy), Err(Unsupported::Missing("armor class")));
}

#[test]
fn ethereal_and_class_item_types_quarter_the_offer() {
    let t = tables();
    let eth = PriceItem { ethereal: true, ..item("wpn") };
    // 1000 / 4 = 250; 250 * 512 / 1024
    assert_eq!(gold(&t, &eth, &ctx(), Transaction::Sell), Ok(125));
    assert_eq!(gold(&t, &eth, &ctx(), Transaction::Buy), Ok(1000), "the asking price keeps the full cost");
    assert_eq!(gold(&t, &PriceItem { durability: Some((0, 30)), ..eth }, &ctx(), Transaction::Sell), Ok(1), "worn out ethereal: 0, at least 1");
    assert_eq!(gold(&t, &item("abw"), &ctx(), Transaction::Sell), Ok(125), "class-specific item type");
    assert_eq!(gold(&t, &item("abw"), &ctx(), Transaction::Buy), Ok(1000));
}

#[test]
fn magic_affixes_automagic_and_bonus_stats() {
    let t = tables();
    let tohit = [stat(19, 0, 20)];
    let magic = PriceItem { quality: Some(4), prefixes: [2, 0, 0], suffixes: [1, 0, 0], stats: Some(&tohit), ..item("wpn") };
    // Sturdy 100 + 1000 * 2048 / 1024 = 2100, of Health 50 + 1000 * 1024 / 1024 = 1050;
    // tohit bonus 10 + 20 * 1000 * 256 / 1024 = 5010 -> 6010; + 3150 = 9160; sell 9160 * 512 / 1024
    assert_eq!(gold(&t, &magic, &ctx(), Transaction::Buy), Ok(9160));
    assert_eq!(gold(&t, &magic, &ctx(), Transaction::Sell), Ok(4580));
    assert_eq!(gold(&t, &PriceItem { identified: false, ..magic.clone() }, &ctx(), Transaction::Buy), Ok(1000), "unidentified: base only");
    // wire 3 = Big after the Expansion row: 1000 + 1000 * 2048 / 1024
    let big = PriceItem { prefixes: [3, 0, 0], suffixes: [0; 3], stats: Some(NONE), ..magic.clone() };
    assert_eq!(gold(&t, &big, &ctx(), Transaction::Buy), Ok(3000));
    assert_eq!(gold(&t, &PriceItem { prefixes: [9, 0, 0], ..big.clone() }, &ctx(), Transaction::Buy), Err(Unsupported::NoRecord("magicprefix", 9)));
    assert_eq!(gold(&t, &PriceItem { stats: None, ..magic.clone() }, &ctx(), Transaction::Buy), Err(Unsupported::Missing("stats")));
    let by_time = [stat(270, 0, 5)];
    assert_eq!(gold(&t, &PriceItem { stats: Some(&by_time), ..magic.clone() }, &ctx(), Transaction::Buy), Err(Unsupported::ByTime(270)));
    let negative = [stat(19, 0, -5)];
    assert_eq!(gold(&t, &PriceItem { stats: Some(&negative), ..magic }, &ctx(), Transaction::Buy), Err(Unsupported::Unsigned("bonus value")));
    // Fletcher's on a normal item: 10 + 1000 * 512 / 1024 = 510
    assert_eq!(gold(&t, &PriceItem { auto_affix: 1, ..item("wpn") }, &ctx(), Transaction::Buy), Ok(1510));
}

#[test]
fn rare_unique_set_inferior_and_superior() {
    let t = tables();
    let w = item("wpn");
    // 2100 (Sturdy) + 2000 (Big) + 1050 (of Health)
    let rare = PriceItem { quality: Some(6), prefixes: [2, 3, 0], suffixes: [1, 0, 0], ..w.clone() };
    assert_eq!(gold(&t, &rare, &ctx(), Transaction::Buy), Ok(6150));
    // unique 5000 + 1000 * 2048 / 1024 = 7000 -> 8000; sell 4000
    let unique = PriceItem { quality: Some(7), quality_row: QualityRow::Row(0), ..w.clone() };
    assert_eq!(gold(&t, &unique, &ctx(), Transaction::Buy), Ok(8000));
    assert_eq!(gold(&t, &unique, &ctx(), Transaction::Sell), Ok(4000));
    assert_eq!(gold(&t, &PriceItem { quality_row: QualityRow::NoRow, ..unique.clone() }, &ctx(), Transaction::Buy), Ok(1000), "priced as magic");
    assert_eq!(gold(&t, &PriceItem { quality_row: QualityRow::Unknown, ..unique }, &ctx(), Transaction::Buy), Err(Unsupported::Missing("unique row")));
    // set 200 + 1000 * 1024 / 1024
    let set = PriceItem { quality: Some(5), quality_row: QualityRow::Row(0), ..w.clone() };
    assert_eq!(gold(&t, &set, &ctx(), Transaction::Buy), Ok(2200));
    assert_eq!(gold(&t, &PriceItem { quality_row: QualityRow::NoRow, ..set }, &ctx(), Transaction::Buy), Ok(1000));
    // inferior: 1000 + 1000 / -2
    let low = PriceItem { quality: Some(1), ..w.clone() };
    assert_eq!(gold(&t, &low, &ctx(), Transaction::Buy), Ok(500));
    assert_eq!(gold(&t, &low, &ctx(), Transaction::Sell), Ok(250));
    // superior: bonus stats only
    let tohit = [stat(19, 0, 20)];
    assert_eq!(gold(&t, &PriceItem { quality: Some(3), stats: Some(&tohit), ..w }, &ctx(), Transaction::Buy), Ok(6010));
}

#[test]
fn large_values_divide_before_multiplying_and_the_offer_is_capped() {
    let t = tables();
    let big = PriceItem { quality: Some(4), prefixes: [3, 0, 0], ..item("big") };
    // 70000 > 65535: 2048 * (70000 / 1024) = 2048 * 68 = 139264 -> 209264; store 1024 * (209264 / 1024) = 1024 * 204
    assert_eq!(gold(&t, &big, &ctx(), Transaction::Buy), Ok(208896));
    // offer (209264 / 1024) * 512 = 104448, capped by max buy
    assert_eq!(gold(&t, &big, &ctx(), Transaction::Sell), Ok(5000));
    assert_eq!(gold(&t, &big, &PriceContext { difficulty: 2, ..ctx() }, Transaction::Sell), Ok(35000));
}

#[test]
fn quivers_stacks_and_tomes() {
    let t = tables();
    let arrows = PriceItem { quantity: Some(350), ..item("aqv") };
    // 350 * 100 / 1024 = 34 (no quantity multiply for quivers); offer 34 * 512 / 1024
    assert_eq!(gold(&t, &arrows, &ctx(), Transaction::Buy), Ok(34));
    assert_eq!(gold(&t, &arrows, &ctx(), Transaction::Sell), Ok(17));
    assert_eq!(gold(&t, &item("aqv"), &ctx(), Transaction::Buy), Err(Unsupported::Missing("quantity")));
    let knives = PriceItem { quantity: Some(30), ..item("tkf") };
    // store 300 * 30; offer 300 * 512 / 1024 = 150, refill 300 * 128 / 1024 = 37 per missing knife:
    // 150 * 60 - 37 * (60 - 30) = 7890, capped 5000 in normal
    assert_eq!(gold(&t, &knives, &ctx(), Transaction::Buy), Ok(9000));
    assert_eq!(gold(&t, &knives, &ctx(), Transaction::Sell), Ok(5000));
    let nightmare = PriceContext { difficulty: 1, ..ctx() };
    assert_eq!(gold(&t, &knives, &nightmare, Transaction::Sell), Ok(7890));
    // +40 stack: 150 * 100 - 37 * 70
    let extra = [stat(254, 0, 40)];
    assert_eq!(gold(&t, &PriceItem { stats: Some(&extra), ..knives.clone() }, &nightmare, Transaction::Sell), Ok(12410));
    let refill = [stat(253, 0, 1)];
    assert_eq!(gold(&t, &PriceItem { stats: Some(&refill), ..knives }, &nightmare, Transaction::Sell), Ok(9000), "replenishing: no refill share");
    // tome: 150 + 10 * 50, no quantity multiply for books
    let tome = PriceItem { quantity: Some(10), scroll_type: Some(0), ..item("tbk") };
    assert_eq!(gold(&t, &tome, &ctx(), Transaction::Buy), Ok(650));
    assert_eq!(gold(&t, &PriceItem { scroll_type: Some(5), ..tome }, &ctx(), Transaction::Buy), Err(Unsupported::NoRecord("books", 5)));
}

#[test]
fn ears_body_parts_sockets_staff_skills_and_charges() {
    let t = tables();
    // ear: 200 * 30
    assert_eq!(gold(&t, &PriceItem { ear_level: Some(30), ..item("gcv") }, &ctx(), Transaction::Buy), Ok(6000));
    // body part: 8 * monstats Level(N) 40 + 25
    let heart = PriceItem { monster_file: Some(0), ..item("hrt") };
    assert_eq!(gold(&t, &heart, &PriceContext { difficulty: 1, ..ctx() }, Transaction::Buy), Ok(345));
    assert_eq!(gold(&t, &item("hrt"), &ctx(), Transaction::Buy), Err(Unsupported::Missing("monster row")));
    // two fillers: + 200 / 2 each
    let fillers: &[&str] = &["gcv", "gcv"];
    let socketed = PriceItem { socket_fillers: Some(fillers), ..item("wpn") };
    assert_eq!(gold(&t, &socketed, &ctx(), Transaction::Buy), Ok(1200));
    assert_eq!(gold(&t, &socketed, &ctx(), Transaction::Sell), Ok(600));
    let unknown: &[&str] = &["zzz"];
    assert_eq!(gold(&t, &PriceItem { socket_fillers: Some(unknown), ..item("wpn") }, &ctx(), Transaction::Buy), Err(Unsupported::NoItemRow("zzz".into())));
    assert_eq!(gold(&t, &PriceItem { socket_fillers: None, ..item("wpn") }, &ctx(), Transaction::Buy), Err(Unsupported::Missing("socket fillers")));
    // staff with +2 Fire Bolt: (2 * 2 - 1) * (1000 + 256 * 500 / 1024) = 3375 -> 3875;
    // offer (3) * (1000 + 256 * 500 / 4096 = 31) = 3093 -> 3593; 3593 * 512 / 1024 = 1796
    let skill = [stat(107, 36, 2)];
    let staff = PriceItem { stats: Some(&skill), ..item("stf") };
    assert_eq!(gold(&t, &staff, &ctx(), Transaction::Buy), Ok(3875));
    assert_eq!(gold(&t, &staff, &ctx(), Transaction::Sell), Ok(1796));
    assert_eq!(gold(&t, &PriceItem { stats: Some(&skill), ..item("wpn") }, &ctx(), Transaction::Buy), Ok(1000), "no staff mods: no item skill");
    // Teleport level 3 charges 17 / 20: 10000 * (3 + 2 * (18 / 6) + 2) = 110000 > 65535: 256 * (110000 / 1024) = 27392;
    // (1000 + 27392) * 3 / 20 = 4258 at full durability
    let charges = [stat(204, (54 << 6) | 3, (20 << 8) | 17)];
    assert_eq!(gold(&t, &PriceItem { stats: Some(&charges), ..item("wpn") }, &ctx(), Transaction::Repair), Ok(4258));
}

#[test]
fn gamble_and_start_items() {
    let t = tables();
    let gamble = |i: PriceItem| gold(&t, &PriceItem { format: Some(1), ..i }, &ctx(), Transaction::Gamble);
    assert_eq!(gamble(item("rin")), Ok(2500), "rings by gamble cost");
    // uber share 100 * (40 - 30) / 2 + 1 = 501, ultra share max(100 * (40 - 50) / 4 + 1, 0) = 0;
    // base 501 * 3000 + 1 * 1000 * (10000 - 501) = 11002000; (81 / 3 + 20) * (1100 + 250 * (40 - 5) / 3) / 15 = 47 * 4016 / 15
    assert_eq!(gamble(item("wpn")), Ok(12583));
    let c = PriceContext { reduced_prices: Some(10), ..ctx() };
    assert_eq!(gold(&t, &PriceItem { format: Some(1), ..item("wpn") }, &c, Transaction::Gamble), Ok(12583 - 1258));
    assert_eq!(gold(&t, &item("rin"), &ctx(), Transaction::Gamble), Err(Unsupported::Missing("item format")));
    assert_eq!(gold(&t, &PriceItem { format: Some(0), ..item("rin") }, &ctx(), Transaction::Gamble), Ok(2500));
    let no_level = PriceContext { player_level: None, ..ctx() };
    assert_eq!(gold(&t, &PriceItem { format: Some(1), ..item("wpn") }, &no_level, Transaction::Gamble), Err(Unsupported::Missing("player level")));
    let start = PriceItem { start_item: true, ..item("wpn") };
    assert_eq!(gold(&t, &start, &ctx(), Transaction::Buy), Ok(1));
    assert_eq!(gold(&t, &start, &ctx(), Transaction::Sell), Ok(1));
    assert_eq!(gold(&t, &PriceItem { identified: false, ..start }, &ctx(), Transaction::Repair), Ok(0), "the repair check comes first");
}

#[test]
fn repair_all_sums_the_damaged_worn_items() {
    let t = tables();
    let worn = PriceItem { durability: Some((10, 30)), ..item("wpn") };
    let coat = PriceItem { durability: Some((40, 40)), armor_class: Some(15), ..item("arm") };
    let knives = PriceItem { quantity: Some(30), ..item("tkf") };
    let all = |items: &[PriceItem]| t.repair_all(items, &ctx()).map(|p| p.gold);
    // 83 (the worn sword, see the repair test) + 37 * (60 - 30) (knife refill: rep mult 300 * 128 / 1024 per knife);
    // the coat at full durability adds nothing
    assert_eq!(all(&[worn.clone(), coat.clone(), knives.clone()]), Ok(83 + 1110));
    assert_eq!(all(&[coat.clone()]), Ok(0));
    assert_eq!(all(&[]), Ok(0));
    assert_eq!(all(&[PriceItem { ethereal: true, ..knives.clone() }]), Ok(0), "an ethereal stack is not refilled");
    let full = [stat(253, 0, 1)];
    assert_eq!(all(&[PriceItem { stats: Some(&full), ..knives.clone() }]), Ok(1), "replenishing: counted, no refill share, at least 1");
    assert_eq!(all(&[PriceItem { quantity: None, ..knives }]), Err(Unsupported::Missing("quantity")));
    // a used charge counts the item whatever its durability: 4258 (the charges test, full durability); an ethereal
    // item counts with price 0 (not repairable); full charges add nothing
    let used = [stat(204, (54 << 6) | 3, (20 << 8) | 17)];
    let full_charges = [stat(204, (54 << 6) | 3, (20 << 8) | 20)];
    assert_eq!(all(&[PriceItem { stats: Some(&used), ..item("wpn") }, coat.clone()]), Ok(4258));
    assert_eq!(all(&[PriceItem { stats: Some(&used), ethereal: true, ..item("wpn") }]), Ok(0));
    assert_eq!(all(&[PriceItem { stats: Some(&full_charges), ..item("wpn") }]), Ok(0));
    assert_eq!(all(&[PriceItem { stats: Some(&full_charges), ..worn.clone() }]), Ok(83));
    assert_eq!(all(&[PriceItem { stats: None, ..worn.clone() }]), Err(Unsupported::Missing("stats")));
    assert_eq!(all(&[PriceItem { durability: None, ..worn }]), Err(Unsupported::Missing("durability")));
}

#[test]
fn repair_tip_follows_the_classic_smith_cursor_check() {
    let t = tables();
    let tip = |i: PriceItem| t.repair_tip(&i, &ctx());
    let cost = |gold| Ok(RepairTip::Cost(ComputedPrice { gold, transaction: Transaction::Repair }));
    let worn = PriceItem { durability: Some((10, 30)), ..item("wpn") };
    assert_eq!(tip(PriceItem { identified: false, stats: None, ..worn.clone() }), Ok(RepairTip::Unidentified), "checked first");
    assert_eq!(tip(worn.clone()), cost(83));
    assert_eq!(tip(item("wpn")), Ok(RepairTip::NoLine), "full durability");
    // knives: 37 * (60 - 30), see repair all; a full stack has no line
    assert_eq!(tip(PriceItem { quantity: Some(30), ..item("tkf") }), cost(1110));
    assert_eq!(tip(PriceItem { quantity: Some(60), ..item("tkf") }), Ok(RepairTip::NoLine));
    let used = [stat(204, (54 << 6) | 3, (20 << 8) | 17)];
    assert_eq!(tip(PriceItem { stats: Some(&used), ..item("wpn") }), cost(4258), "a used charge at full durability");
    assert_eq!(tip(PriceItem { ethereal: true, ..worn.clone() }), Ok(RepairTip::NoLine), "not repairable");
    let indestructible = [stat(152, 0, 1)];
    assert_eq!(tip(PriceItem { stats: Some(&indestructible), ..worn.clone() }), Ok(RepairTip::NoLine));
    assert_eq!(tip(item("rin")), Ok(RepairTip::NoLine), "ring: no repair type");
    assert_eq!(tip(PriceItem { durability: None, ..worn.clone() }), Err(Unsupported::Missing("durability")));
    assert_eq!(tip(PriceItem { stats: None, ..worn }), Err(Unsupported::Missing("stats")));
}

#[test]
fn missing_tables_and_columns_leave_the_feed_without_prices() {
    let mut f = files();
    f.retain(|(k, _)| *k != NPC);
    let feed = PriceFeed::load(reader(f));
    assert!(feed.error().is_some_and(|e| e.contains("npc.txt")));
    assert!(matches!(feed.price(&item("wpn"), &ctx(), Transaction::Buy), Err(Unsupported::NoTables(_))));
    let mut f = files();
    for (k, v) in f.iter_mut() {
        if *k == NPC {
            *v = v.replace("\tmax buy (H)", "");
        }
    }
    assert!(PriceTables::load(reader(f)).is_err_and(|e| e.contains("max buy (H)")));
    assert_eq!(PriceFeed::load(reader(files())).price(&item("wpn"), &ctx(), Transaction::Buy), Ok(ComputedPrice { gold: 1000, transaction: Transaction::Buy }));
}

#[test]
fn repair_all_matches_single_item_sum_including_charges_and_guards_overmax_durability() {
    let t = tables();
    let worn = PriceItem { durability: Some((10, 30)), ..item("wpn") };
    let used = [stat(204, (54 << 6) | 3, (20 << 8) | 17)];
    let charged_wand = PriceItem { stats: Some(&used), ..item("wpn") };
    let overmax = PriceItem { durability: Some((35, 30)), ..item("wpn") };
    let zero_max_charge = [stat(204, (54 << 6) | 3, 0)];
    let zero_charge_item = PriceItem { stats: Some(&zero_max_charge), ..item("wpn") };

    let single_sum: u32 = [&worn, &charged_wand, &overmax, &zero_charge_item]
        .into_iter()
        .map(|i| match t.repair_tip(i, &ctx()).unwrap() {
            RepairTip::Cost(p) => p.gold,
            RepairTip::NoLine | RepairTip::Unidentified => 0,
        })
        .sum();
    let repair_all = t
        .repair_all(&[worn, charged_wand, overmax.clone(), zero_charge_item.clone()], &ctx())
        .unwrap()
        .gold;
    assert_eq!(repair_all, single_sum, "Repair All quote must match the sum of single-item repair tips");
    assert_eq!(t.repair_all(&[overmax], &ctx()).map(|p| p.gold), Ok(0), "durability >= max adds no repair cost");
    assert_eq!(t.repair_all(&[zero_charge_item], &ctx()).map(|p| p.gold), Ok(0), "zero max charges never divide by zero");
}
