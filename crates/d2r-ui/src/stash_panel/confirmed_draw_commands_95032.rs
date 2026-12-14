//! Installed 95032 CPU regression. Inspect finished draw commands, including atlas
//! coordinates, so equal-width digits and stale page contents cannot pass by size.
use super::*;
use crate::assets::{Face, GameReader};
use crate::draw::{Quad, Tex};
use crate::stash_tabs::{AdvancedCount, COUNT_INSET, COUNT_POINTS, StashCaps, StashTabsLayout};
use crate::text::Fonts;
use crate::ui::{Input, UiState};

fn glyphs(quads: &[Quad], below: f32) -> Vec<[[f32; 4]; 3]> {
    quads
        .iter()
        .filter(|q| matches!(q.tex, Tex::Glyphs) && q.dst[1] + q.dst[3] * 0.5 >= below)
        .map(|q| [q.src, q.dst, q.tint])
        .collect()
}

#[test]
fn installed_95032_confirmed_stash_draw_commands() {
    d2r_assets::gamefiles::require();
    let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let layout = StashLayout::load(&assets, Variant::Expansion).unwrap();
    let tree = inventory_layout::merged(&assets, EXPANSION_FILE, 0);
    let extra = StashTabsLayout::from_tree(&tree, &assets.profile).unwrap();
    let t = layout.transform([1920., 1080.]);
    let below = t.rect(layout.tabs.as_ref().unwrap().tab_rect(0)).bottom();
    let nav = |r: LRect| {
        t.rect(LRect {
            x: extra.nav_at[0] + r.x,
            y: extra.nav_at[1] + r.y,
            ..r
        })
    };
    let arrow = nav(extra.right.as_ref().unwrap().rect);
    let cursor = [arrow.x + arrow.w * 0.5, arrow.y + arrow.h * 0.5];
    let gold = layout.gold_amount.as_ref().unwrap();
    let withdraw = assets.sheet(&layout.withdraw.as_ref().unwrap().sheet).unwrap();
    let icon = "items/misc/potion/lesser_healing_potion";
    let potion = assets.sheet(icon).expect("installed potion");
    let mut panel = StashPanel::default();
    panel.set_open(true);
    let mut caps = StashCaps {
        shared_pages: 2,
        shared_gold: Some(999), // Must never replace a missing confirmed frame balance.
        advanced: Some(Vec::new()),
        ..Default::default()
    };
    panel.tabs.set_caps(caps.clone());
    assert!(panel.tabs.select(SHARED));

    // Reuse the same font atlas for the independent label draws and the actual frame.
    // The entire area below BankTabs must contain exactly the expected text.
    let mut check = |panel: &mut StashPanel,
                     input: Input,
                     confirmed: Option<(usize, u8)>,
                     (column, row, gold_bank): (u8, u8, Option<u32>),
                     tab: usize,
                     page_number: u32,
                     visible: bool,
                     counts: &[(usize, &str)]| {
        let valid = Item {
            id: 129,
            label: "",
            icon: Some(icon),
            size: [1, 1],
            location: Location::Bag { column, row },
        };
        let invalid = Item {
            id: 130,
            location: Location::Bag { column: 10, row: 0 },
            ..valid
        };
        let items = [valid, invalid];
        let stash = Inventory {
            size: [10, 10],
            equipment: &[],
            items: &items,
        };
        let frame = StashFrame {
            stash: &stash,
            gold_bank,
            carried: None,
            inventory: None,
        };
        let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
        assert_eq!(panel.draw_confirmed(&mut ui, &layout, &frame, confirmed, false, false), None);
        let quads = ui.finish().0.quads;
        let sprites = |sheet: &crate::assets::SheetRef| {
            quads
                .iter()
                .filter(|q| matches!(&q.tex, Tex::Sheet(s) if std::sync::Arc::ptr_eq(s, sheet)))
                .map(|q| (q.src, q.dst, q.tint))
                .collect::<Vec<_>>()
        };
        assert_eq!(sprites(&assets.sheet(&extra.backgrounds[tab]).unwrap()).len(), 1);
        assert_eq!(sprites(&withdraw).len(), usize::from(visible), "{confirmed:?}");
        let mut reference_state = UiState::default();
        let mut reference = Ui::new(&assets, &mut fonts, &input, &mut reference_state, 1920, 1080);
        t.paint(&mut reference, |ui| {
            let mut expected = Vec::new();
            if visible {
                let r = t.rect(layout.grid.footprint(column, row, [1, 1]));
                expected.push((
                    potion.frame_rect(0).map(|v| v as f32),
                    [r.x, r.y, ui.px(potion.frame_w as f32), ui.px(potion.h as f32)],
                    [1.; 4],
                ));
            }
            assert_eq!(sprites(&potion), expected, "{confirmed:?}");
            let inset = COUNT_INSET.map(|v| ui.px(v));
            let mut label = |text: &str, style: &Style, rect: Rect| {
                let start = ui.mark();
                ui.text(text, style, rect);
                assert!(ui.mark() > start, "no reference glyphs for {text}");
            };
            if tab == SHARED {
                let (r, key, style) = extra.page_text.as_ref().unwrap();
                let template = assets.text(key);
                assert_eq!(template.matches("%u").count(), 2);
                let text = template.replacen("%u", &page_number.to_string(), 1).replacen("%u", "2", 1);
                label(&text, style, nav(*r));
                if visible && let Some(value) = gold_bank {
                    label(&value.to_string(), &gold.style, t.rect(gold.rect));
                }
            } else {
                let style = Style::new(Face::Exocet, COUNT_POINTS, crate::style::WHITE).align(HAlign::Right, VAlign::Bottom);
                for &(index, text) in counts {
                    let mut r = t.rect(extra.slots(tab)[index].rect);
                    r.w -= inset[0];
                    r.h -= inset[1];
                    label(text, &style, r);
                }
            }
        });
        assert_eq!(
            glyphs(&quads, below),
            glyphs(&reference.finish().0.quads, 0.),
            "tab {tab}, page {page_number}, confirmation {confirmed:?}, gold {gold_bank:?}"
        );
    };

    let first = (9, 9, Some(127));
    let second = (2, 4, Some(721));
    let idle = || Input {
        cursor: [-1., -1.],
        ..Default::default()
    };
    check(&mut panel, idle(), Some((SHARED, 0)), first, SHARED, 1, true, &[]);
    let press = Input {
        cursor,
        pressed: true,
        down: true,
        ..Default::default()
    };
    check(&mut panel, press, Some((SHARED, 0)), first, SHARED, 1, true, &[]);
    let release = Input {
        cursor,
        released: true,
        ..Default::default()
    };
    check(&mut panel, release, Some((SHARED, 0)), first, SHARED, 2, false, &[]);
    assert_eq!(panel.take_navigation(), Some(TabsEvent::SharedPage(1)));
    for stale in [None, Some((SHARED, 0)), Some((PERSONAL, 0)), Some((SHARED, 2)), Some((99, 1))] {
        check(&mut panel, idle(), stale, first, SHARED, 2, false, &[]);
    }
    for payload in [second, (2, 4, None), (2, 4, Some(0))] {
        check(&mut panel, idle(), Some((SHARED, 1)), payload, SHARED, 2, true, &[]);
    }
    panel.tabs.set_page(0);
    check(&mut panel, idle(), Some((SHARED, 1)), second, SHARED, 1, false, &[]);
    check(&mut panel, idle(), Some((SHARED, 0)), first, SHARED, 1, true, &[]);

    // Nonzero counts arrive out of widget order. Zero, absent and other-tab
    // entries must produce no digits. No icon is supplied for count-only data.
    for (tab, len) in [(2, 35), (3, 23), (4, 33)] {
        let slots = extra.slots(tab);
        assert_eq!(slots.len(), len);
        let entry = |code: &str, count| AdvancedCount {
            code: code.into(),
            count,
            icon: None,
        };
        caps.advanced = Some(vec![
            entry(&slots[len - 1].code, 42),
            entry(&slots[1].code, 0),
            entry(&extra.slots(if tab == 2 { 3 } else { 2 })[0].code, 85),
            entry(&slots[0].code, 24),
        ]);
        panel.tabs.set_caps(caps.clone());
        assert!(panel.tabs.select(tab));
        check(
            &mut panel,
            idle(),
            Some((tab, 0)),
            first,
            tab,
            0,
            false,
            &[(0, "24"), (len - 1, "42")],
        );
        caps.advanced = Some(Vec::new());
        panel.tabs.set_caps(caps.clone());
        check(&mut panel, idle(), Some((tab, 0)), first, tab, 0, false, &[]);
    }
}
