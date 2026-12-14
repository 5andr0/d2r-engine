//! The colours of the item description's title lines: the name and, under a set / unique / rare / crafted
//! / runeword name, the base name ([`crate::item_tooltip::ItemFacts::quality`] and `base_quality`). Each line takes one
//! of the installed `_profilehd.json` `TooltipStyle` colours ([`Tint`]). This module only selects which one. It does
//! no drawing and no table read. The presenter passes decoded packet and installed base-row facts.
//!
//! Installed (CPU read 2026-11-27, `data/global/ui/layouts/_profilehd.json` `TooltipStyle`):
//! - `DefaultColor` `$FontColorWhite`, `MagicColor` `$FontColorBlue`, `RareColor` `$FontColorYellow`;
//! - `SetColor` `$FontColorGreen`, `UniqueColor` `$FontColorGoldYellow`, `CraftedColor` `$FontColorOrange`;
//! - `TemperedColor` `$FontColorDarkGreen`, `SocketedColor` / `EtherealColor` `$FontColorGrey`;
//! - `RuneColor` `$FontColorOrange`;
//! - `QuestColor` `$FontColorGoldYellow`, `EventItemsColor` `$FontColorOrange`, `DesecratedColor`;
//! - `HealthPotionColor` / `ManaPotionColor` / `RejuvPotionColor` / `GoldColor` `$FontColorWhite`.
//!
//! The installed item strings carry no colour codes in item names, so the title colour is this selection alone.
//!
//! Rules for inventory hover. The public D2ItemToolkit selector and item-name builder corroborate category
//! precedence for Resurrected, including a rune before the broken flag, a broken item before the event palette,
//! and the embedded gold runeword name on the outer title colour. See ItemTooltip.ts and ItemNameBuilder.ts at
//! 029069e3c76cb8de5dddd3ccddfb641bc8af54f4. Installed profile values and retail visual checks are separate evidence.
//! - **Event items** use `EventItemsColor` from the installed `misc.txt EventItem` flag. The 11
//!   legacy flagged items use orange after the quality check in classic hover and floor labels. D2R
//!   parity, including the 10 newer flagged Worldstone Shards and Colossal Ancient materials, awaits capture.
//!   Source: D2Decomp PR 640 (classic code reconstruction) and the installed table and profile.
//! 1. **Quality colour** for magic, set, rare, unique, crafted and tempered items, on the name and the base line.
//!    Unidentified items keep it: the quality is in the header.
//!    Source: the classic.battle.net item page (magic, rare, crafted, set and unique names).
//! 2. **Runeword** (flag `RUNEWORD` on a low / normal / superior item): the name in `UniqueColor`, the base line in
//!    `SocketedColor`.
//!    Source: community documentation ("runewords display their name in gold"; the base is a grey socketed normal
//!    item): purediablo d2wiki Item_quality, wiki.projectdiablo2.com Item Filtering.
//!    D2ItemToolkit corroborates the embedded gold name marker and the outer grey base on an intact runeword.
//! 3. **Rune** (itemtypes `rune` in the base's type chain): `RuneColor`.
//!    Source: classic.battle.net/diablo2exp/items/runes.shtml, "Runes appear in Orange text".
//! 4. **Low / normal / superior, socketed or ethereal**: `SocketedColor` / `EtherealColor`, both grey.
//!    Source: the same community documentation, "grey if they're ethereal or if they have sockets".
//! 5. **Otherwise** `DefaultColor`. That covers:
//!    - plain items, compact items (gems, potions, gold, keys: white, like the installed potion / gold members);
//!    - an unknown fact;
//!    - a quality outside the 1.14d enumeration.
//!
//! UNRESOLVED (no source, not selected):
//! - Quest name text uses a separate title condition in the inventory presenter;
//! - `DesecratedColor` selection (D2R addition);
//! - the colour of a personalized or ear name.

use crate::item_tooltip::Tint;

/// The item quality as the title rule needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleQuality {
    /// Low quality, normal or superior.
    Plain,
    Magic,
    Set,
    Rare,
    Unique,
    Crafted,
    Tempered,
    /// A quality value outside the 1.14d enumeration.
    Unknown,
}

/// What the packets decoded about the item; `None` = not known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TitleFacts {
    /// The complete header's quality; `None` for a compact item.
    pub quality: Option<TitleQuality>,
    pub socketed: Option<bool>,
    pub ethereal: Option<bool>,
    /// Flag `RUNEWORD`.
    pub runeword: Option<bool>,
    /// itemtypes `rune` is in the base row's type chain.
    pub rune: Option<bool>,
    /// Installed base row `EventItem` flag.
    pub event_item: Option<bool>,
    /// Confirmed broken flag, supplied by the inventory hover caller.
    pub broken: Option<bool>,
}

/// The colour of the name line and of the base name line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleTints {
    pub name: Tint,
    pub base: Tint,
}

/// The title colours of one item (rules in the module note, in that order).
pub fn title_tints(f: TitleFacts) -> TitleTints {
    use TitleQuality as Q;
    let same = |t: Tint| TitleTints { name: t, base: t };
    let yes = |v: Option<bool>| v == Some(true);
    if yes(f.rune) {
        return same(Tint::Rune);
    }
    if f.quality == Some(Q::Plain) && yes(f.runeword) {
        // The name's gold marker is embedded. The base takes the outer rarity/state marker.
        let base = if yes(f.broken) { Tint::Red } else { Tint::Socketed };
        return TitleTints { name: Tint::Unique, base };
    }
    if yes(f.broken) {
        return same(Tint::Red);
    }
    if yes(f.event_item) {
        return same(Tint::EventItems);
    }
    match f.quality {
        Some(Q::Magic) => same(Tint::Magic),
        Some(Q::Set) => same(Tint::Set),
        Some(Q::Rare) => same(Tint::Rare),
        Some(Q::Unique) => same(Tint::Unique),
        Some(Q::Crafted) => same(Tint::Crafted),
        Some(Q::Tempered) => same(Tint::Tempered),
        Some(Q::Plain) if yes(f.socketed) => same(Tint::Socketed),
        Some(Q::Plain) if yes(f.ethereal) => same(Tint::Ethereal),
        Some(Q::Plain | Q::Unknown) | None => same(Tint::Default),
    }
}

#[cfg(test)]
mod tests {
    //! AUTHORED facts only (no game data).
    use super::*;

    fn plain(socketed: bool, ethereal: bool, runeword: bool) -> TitleFacts {
        TitleFacts {
            quality: Some(TitleQuality::Plain),
            socketed: Some(socketed),
            ethereal: Some(ethereal),
            runeword: Some(runeword),
            rune: Some(false),
            event_item: Some(false),
            broken: Some(false),
        }
    }

    #[test]
    fn quality_colours_cover_the_name_and_the_base_line_even_when_socketed_or_ethereal() {
        use TitleQuality as Q;
        let cases = [(Q::Magic, Tint::Magic), (Q::Set, Tint::Set), (Q::Rare, Tint::Rare), (Q::Unique, Tint::Unique)];
        for (q, t) in cases.into_iter().chain([(Q::Crafted, Tint::Crafted), (Q::Tempered, Tint::Tempered)]) {
            let f = TitleFacts { quality: Some(q), socketed: Some(true), ethereal: Some(true), ..Default::default() };
            assert_eq!(title_tints(f), TitleTints { name: t, base: t }, "{q:?}");
        }
    }

    #[test]
    fn runeword_name_is_gold_over_a_grey_base_and_plain_grey_or_white_otherwise() {
        assert_eq!(title_tints(plain(true, false, true)), TitleTints { name: Tint::Unique, base: Tint::Socketed });
        assert_eq!(title_tints(plain(true, true, true)), TitleTints { name: Tint::Unique, base: Tint::Socketed });
        assert_eq!(title_tints(plain(true, false, false)).name, Tint::Socketed);
        assert_eq!(title_tints(plain(false, true, false)).name, Tint::Ethereal);
        assert_eq!(title_tints(plain(false, false, false)).name, Tint::Default);
        let unknown_flags = TitleFacts { quality: Some(TitleQuality::Plain), ..Default::default() };
        assert_eq!(title_tints(unknown_flags).name, Tint::Default, "unknown facts select nothing");
    }

    #[test]
    fn confirmed_event_items_use_the_event_palette_over_quality() {
        for quality in [None, Some(TitleQuality::Plain), Some(TitleQuality::Magic)] {
            let event = TitleFacts { quality, event_item: Some(true), ..Default::default() };
            assert_eq!(title_tints(event), TitleTints { name: Tint::EventItems, base: Tint::EventItems });
        }
        let unknown = TitleFacts { quality: Some(TitleQuality::Magic), ..Default::default() };
        assert_eq!(title_tints(unknown).name, Tint::Magic);
    }

    #[test]
    fn broken_title_precedence_keeps_runes_and_the_embedded_runeword_name() {
        use TitleQuality as Q;
        for quality in [Q::Magic, Q::Rare, Q::Set, Q::Unique, Q::Crafted, Q::Tempered] {
            let broken = TitleFacts { quality: Some(quality), broken: Some(true), ..Default::default() };
            assert_eq!(title_tints(broken), TitleTints { name: Tint::Red, base: Tint::Red });
        }
        let broken = TitleFacts { broken: Some(true), event_item: Some(true), ..Default::default() };
        assert_eq!(title_tints(broken).name, Tint::Red);
        assert_eq!(title_tints(TitleFacts { rune: Some(true), ..broken }).name, Tint::Rune);
        let runeword = TitleFacts { broken: Some(true), ..plain(true, true, true) };
        assert_eq!(title_tints(runeword), TitleTints { name: Tint::Unique, base: Tint::Red });
    }

    #[test]
    fn runes_are_orange_and_other_compact_or_unknown_items_white() {
        let rune = TitleFacts { rune: Some(true), ..Default::default() };
        assert_eq!(title_tints(rune).name, Tint::Rune);
        assert_eq!(title_tints(TitleFacts::default()).name, Tint::Default, "compact item, not a rune");
        let odd = TitleFacts { quality: Some(TitleQuality::Unknown), socketed: Some(true), ..Default::default() };
        assert_eq!(title_tints(odd).name, Tint::Default, "a quality outside 1.14d has no documented rule");
    }
}
