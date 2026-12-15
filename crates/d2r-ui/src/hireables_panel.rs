//! The hireling's party frame: the installed `HireablesPanel` entry of the local player's hireling, drawn as its
//! portrait, its life bar and its name. Display only: it draws what the product supplies and what the installed data
//! resolves. It is separate from the hireling inventory panel ([`crate::hireling_panel`]).
//!
//! SOURCE (installed `data/global/ui/layouts/hireablespanelhd.json`, read through [`Assets::layout`] and
//! `_profilehd.json`; read on the frozen 3.3.93847 host):
//! - root `HireablesPanel`: `priority` -100, `rect` x 46 y 266 (no `anchor`: the output's top-left), `nextIconOffset`
//!   y 204, `summonsUseSecondSet` true with `secondSetPosition` / `nextIconOffsetSecondSet`, `tooltipOffset`,
//!   `baseTransparency` 0.65, `mercenaryIconTooltipMouseoverDelay` 700, `allyPlayerFontColor` `$FontColorGold`,
//!   `allyNPCFontColor` `$FontColorVeryLightGray` (240, 240, 240), a commented `testPartyIcons`.
//! - one child `AbstractImageWidget` `Template` (no `rect`, no file: the product sets the picture of each entry)
//!   with `TextBoxWidget` `Name` (`anchor` y 0.98, Formal, `$SmallFontSize`, `$FontColorGold`, left), `TextBoxWidget`
//!   `Counter` (`rect` 12, 70) and `HealthBarWidget` `Health` (`rect` y -19, 120 x 18, `transparency` 0.95,
//!   `backgroundTransparency` 0.95; no `normalColor`, `criticalHealthPercent`, `warningHealthPercent`).
//! - STATIC (installed `pettype.txt`, row `hireable`): `drawhp` 1, `partysend` 1, `icontype` 0, `name` empty,
//!   `baseicon` `rogueicon`, `mclass#` / `micon#` 338 `act2hireableicon`, 359 `act3hireableicon`, 560 and 561
//!   `barbhirable_icon` (the product resolves the name: `HirelingTables::class_icon` in d2r-client).
//! - Installed art (CASC listing of the same host, `data/hd/global/ui/hireables/`): every pettype icon as a 120 x 120
//!   `SpA1` sprite, plus `healthbar.sprite` (166 x 18, green) and `healthbarback.sprite` (166 x 18, black). No layout
//!   names these files; the folder and the capture below tie them to this entry.
//! - Retail capture (netzwelt.de, article of 2021-10-25, image 321827, 1600 x 900,
//!   a retail PC build of that date, exact build not stated, Act 2 hireling "Rasan" at full life, scale 900 /
//!   2160): the portrait is the installed `act2hireableicon` with its frame, 120 x 120 units at x 46; the green bar is
//!   `healthbar` stretched to the `Health` rect, directly above the portrait (rect y -19, 120 x 18); the hireling's
//!   name is under the portrait, left aligned at x 46, light grey (`allyNPCFontColor`, not the `Name` style's gold).
//!   Measured, not copied: portrait origin y about 59 units in that build, against the installed `rect` y 266.
//! - Life source (public legacy code reconstruction, D2MOO 2d43228, `SCmd.cpp` `SCMD_SendUnitLifeAndPositionUpdate`,
//!   `Units.cpp` `UNITS_GetCurrentLifePercentage`): the owner receives 0x7F with `100 * life / max life` for each
//!   living pet of a `partysend` type. D2R parity of this classic finding is a HYPOTHESIS.
//!
//! Rules:
//! - Entry origins ([`Slot`]): the first set starts at the panel `rect` and steps by `nextIconOffset`; with
//!   `summonsUseSecondSet` the second set starts at `rect` + `secondSetPosition` (46, 60) and steps by
//!   `nextIconOffsetSecondSet`. 4K retail captures show the local player's hireling as the first entry
//!   of the second set (the top row at y 60), its summons follow it in that row, the party's other players run down
//!   the first set from y 266, and the top row stays empty while the hireling is dead.
//! - Portrait: [`ICON_DIR`]`/<pettype icon>` at the entry origin, at its sprite size (CAPTURE: 120 x 120 units).
//! - Bar: [`BAR_BACK_SPRITE`] stretched to the `Health` rect, then [`BAR_SPRITE`] over it, cut to the 0x7F
//!   percentage from the left (CAPTURE: 48 of 120 units at 40 %, 19 of 120 at about 16 %). No bar without a 0x7F
//!   percentage or with `drawhp` 0. A dead or dismissed hireling is not published (0x7A), so no entry is drawn.
//! - Name: the `Name` box at its `anchor` of the portrait, the `Name` style with `allyNPCFontColor` (CAPTURE: grey),
//!   top aligned (HYPOTHESIS fitted to the capture: glyph tops about 10 units under the anchor).
//! - Opacity (HYPOTHESIS): the portrait at `baseTransparency`, the bar at `transparency` and its back at
//!   `backgroundTransparency`, both times `baseTransparency`; the name opaque. The capture measures about 0.40 of
//!   the sprite level for the portrait, 0.31..0.47 for the bar and 0.85 for the name, so the exact values stay
//!   UNRESOLVED (JPEG, brightness and the 2021 values unknown).
//! - A layout that sets `normalColor` with both state percentages 0 (the monster title's fields) fills the bar
//!   with that colour instead of the sprite ([`HireablesLayout::bar_colors`]).
//!
//! - Bar colour by life ([`HireablesLayout::bar_colors_for_life`]): the measured green, orange (209, 133, 33) below
//!   50 % and red (240, 4, 29) below 25 %. In 4K retail captures, 40 % is orange and about 16 % is
//!   red. The thresholds are the classic `DrawHealthBar` rule (jaenster/redivivus `D2Client/UI/Hireables.cpp`,
//!   public legacy code reconstruction, MIT: `nHpPercent < 50`, then `< 25`).
//!
//! UNRESOLVED, not drawn:
//! - a poisoned hireling's bar colour (no retail capture);
//! - the `Counter` (`icontype` 0: no counter).

use serde_json::Value;

use crate::assets::Assets;
use crate::draw::Rect;
use crate::jsonc::{self, LRect, Profile};
use crate::layout::WidgetNode;
use crate::style::style_of;
use crate::text::{Style, VAlign};
use crate::ui::Ui;

pub const LAYOUT: &str = "hireablespanelhd.json";
/// Sheet folder of the pettype party icons (`data/hd/global/ui/hireables/<icon>.sprite`).
pub const ICON_DIR: &str = "hireables";
/// The party frame's bar art (module note: installed, named by no layout).
pub const BAR_SPRITE: &str = "hireables/healthbar";
pub const BAR_BACK_SPRITE: &str = "hireables/healthbarback";

/// The `HealthBarWidget` `Health` of the entry template (layout units, relative to the entry origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarLayout {
    pub rect: LRect,
    pub transparency: Option<f32>,
    pub background_transparency: Option<f32>,
    /// `normalColor` (0..1 channels), when the layout sets it.
    pub normal_color: Option<[f32; 3]>,
    pub warning_percent: Option<f32>,
    pub critical_percent: Option<f32>,
}

/// The `TextBoxWidget` `Name` of the entry template.
#[derive(Clone, Copy, Debug)]
pub struct NameLayout {
    /// `anchor` (fraction of the portrait size).
    pub anchor: [f32; 2],
    /// The `Name` style with the panel's `allyNPCFontColor` (module note), top aligned.
    pub style: Style,
}

/// The installed panel's values the hireling entry uses.
#[derive(Clone, Debug)]
pub struct HireablesLayout {
    /// Panel `rect` x, y (layout units from the output's top-left).
    pub origin: [f32; 2],
    /// `nextIconOffset` (first set).
    pub next_offset: [f32; 2],
    pub bar: BarLayout,
    /// `baseTransparency`.
    pub base_transparency: Option<f32>,
    pub name: Option<NameLayout>,
    /// `mercenaryIconTooltipMouseoverDelay` (milliseconds).
    pub tooltip_delay_ms: Option<f32>,
    /// With `summonsUseSecondSet`: the second set's first origin (`rect` + `secondSetPosition`) and its step
    /// (`nextIconOffsetSecondSet`), layout units.
    pub second_set: Option<([f32; 2], [f32; 2])>,
}

/// An entry place of the panel (module note).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// Entry `n` of the first set (the party's other players).
    First(usize),
    /// Entry `n` of the second set (the own hireling, then its summons); the first set when the layout has none.
    Second(usize),
}

/// The party frame bar colour was measured in two 4K retail captures, one showing Heart of
/// Wolverine and one showing multiple Dire Wolves. In both,
/// every pixel of the full bars is (19, 93, 5), flat over the 18 rows, with no background showing through. The
/// installed `HealthBarWidget` `Health` sets no colour, and the `healthbar.sprite` art has a vertical gradient that the
/// captures do not show, so the colour is measured, not derived (UI look absent from the layout files).
pub const MEASURED_BAR_RGBA: [f32; 4] = [19. / 255., 93. / 255., 5. / 255., 1.];
/// `D2R_CLIENT_BAR_MEASURED=0` draws the `healthbar` sprite bar again.
pub const MEASURED_BAR_ENV: &str = "D2R_CLIENT_BAR_MEASURED";
/// The bar below half life (module note), measured on the 4K retail capture.
pub const LOW_BAR_RGBA: [f32; 4] = [209. / 255., 133. / 255., 33. / 255., 1.];
/// The bar below a quarter of life (module note), measured on the 4K retail capture.
pub const CRITICAL_BAR_RGBA: [f32; 4] = [240. / 255., 4. / 255., 29. / 255., 1.];
/// Portrait RGB tint while server-confirmed `STATE_POISON` (states.txt row 2) is active on the unit.
pub const POISON_PORTRAIT_TINT: [f32; 3] = [0.35, 1.0, 0.35];
/// Horizontal clearance in 2160p layout units applied to the top-row second set (hireling + summons)
/// when the `/fps` top-left readout (`x = 24`, two lines at `y = 24..112`) is active, keeping portraits
/// clear of `/fps` across 720p-4K while party allies stay below `/fps` at `y = 266`.
pub const FPS_CLEARANCE_X: f32 = 200.0;

/// Returns the portrait image tint RGBA for `alpha` with optional poison green tinting.
pub const fn portrait_tint(poisoned: bool, alpha: f32) -> [f32; 4] {
    if poisoned {
        [POISON_PORTRAIT_TINT[0], POISON_PORTRAIT_TINT[1], POISON_PORTRAIT_TINT[2], alpha]
    } else {
        [1., 1., 1., alpha]
    }
}

/// Fill and background colours of the bar (RGBA, 0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarColors {
    pub fill: [f32; 4],
    pub background: [f32; 4],
}

/// Pixel rectangles of the hireling's bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarGeometry {
    pub bar: Rect,
    pub fill: Rect,
}

impl HireablesLayout {
    pub fn load(assets: &Assets) -> Result<Self, String> {
        Self::from_tree(&assets.layout(LAYOUT), &assets.profile)
    }

    pub fn from_tree(tree: &Value, profile: &Profile) -> Result<Self, String> {
        let root = WidgetNode::from_value(tree).map_err(|e| format!("{LAYOUT}: {e}"))?;
        if root.kind() != "HireablesPanel" {
            return Err(format!("{LAYOUT}: no HireablesPanel"));
        }
        let f = root.resolved_fields(profile).unwrap_or(Value::Null);
        let template = root.at_path(&["Template"]).map_err(|e| format!("{LAYOUT}: {e}"))?.ok_or_else(|| format!("{LAYOUT}: no Template"))?;
        let health = template.at_path(&["Health"]).map_err(|e| format!("{LAYOUT}: {e}"))?.ok_or_else(|| format!("{LAYOUT}: no Template/Health"))?;
        if health.kind() != "HealthBarWidget" {
            return Err(format!("{LAYOUT}: Template/Health is a {}", health.kind()));
        }
        let h = health.resolved_fields(profile).unwrap_or(Value::Null);
        // The template has no rect in the installed file; one would offset the bar (flattening rule).
        let t = jsonc::rect_of(template.resolved_fields(profile).unwrap_or(Value::Null).get("rect"));
        let r = jsonc::rect_of(h.get("rect"));
        let color = h.get("normalColor").filter(|c| c.is_object()).map(|c| {
            let ch = |k: &str| jsonc::num(c.get(k)).unwrap_or(0.);
            [ch("r"), ch("g"), ch("b")]
        });
        let npc_color = jsonc::color_of(f.get("allyNPCFontColor"));
        let name = template.at_path(&["Name"]).ok().flatten().filter(|n| n.kind() == "TextBoxWidget").map(|n| {
            let nf = n.resolved_fields(profile).unwrap_or(Value::Null);
            let mut style = style_of(nf.get("style").unwrap_or(&Value::Null));
            if let Some(c) = npc_color {
                style.color = c;
            }
            style.v = VAlign::Top;
            NameLayout { anchor: jsonc::xy_of(nf.get("anchor")), style }
        });
        let panel = jsonc::rect_of(f.get("rect"));
        let second_set = f.get("summonsUseSecondSet").and_then(Value::as_bool).unwrap_or(false).then(|| {
            let at = jsonc::xy_of(f.get("secondSetPosition"));
            ([panel.x + at[0], panel.y + at[1]], jsonc::xy_of(f.get("nextIconOffsetSecondSet")))
        });
        Ok(Self {
            origin: [panel.x, panel.y],
            next_offset: jsonc::xy_of(f.get("nextIconOffset")),
            bar: BarLayout {
                rect: LRect { x: t.x + r.x, y: t.y + r.y, ..r },
                transparency: jsonc::num(h.get("transparency")),
                background_transparency: jsonc::num(h.get("backgroundTransparency")),
                normal_color: color,
                warning_percent: jsonc::num(h.get("warningHealthPercent")),
                critical_percent: jsonc::num(h.get("criticalHealthPercent")),
            },
            base_transparency: jsonc::num(f.get("baseTransparency")),
            name,
            tooltip_delay_ms: jsonc::num(f.get("mercenaryIconTooltipMouseoverDelay")),
            second_set,
        })
    }

    /// A plain colour fill when the layout resolves one (module note), else None (the sprite bar).
    pub fn bar_colors(&self) -> Option<BarColors> {
        let b = &self.bar;
        let no_states = b.warning_percent == Some(0.) && b.critical_percent == Some(0.);
        let [r, g, bl] = b.normal_color.filter(|_| no_states)?;
        Some(BarColors { fill: [r, g, bl, b.transparency.unwrap_or(1.)], background: [0., 0., 0., b.background_transparency.unwrap_or(1.)] })
    }

    /// The bar colours the party frame draws: the layout's colour fill when it resolves one, else
    /// (on by default) the colour measured on the retail captures ([`MEASURED_BAR_RGBA`]), opaque, over the black
    /// back at `backgroundTransparency` (the back is not visible on the full bars of the captures: HYPOTHESIS); else
    /// None (the sprite bar).
    pub fn party_bar_colors(&self) -> Option<BarColors> {
        let on = !matches!(std::env::var(MEASURED_BAR_ENV).ok().map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("0" | "off" | "false" | "no"));
        self.bar_colors_measured(on)
    }

    /// [`HireablesLayout::party_bar_colors`] with the measured colour `on` or off.
    pub fn bar_colors_measured(&self, on: bool) -> Option<BarColors> {
        self.bar_colors().or_else(|| on.then(|| BarColors { fill: MEASURED_BAR_RGBA, background: [0., 0., 0., self.bar.background_transparency.unwrap_or(1.)] }))
    }

    /// The bar colours of an entry at a 0x7F `life_percent` (module note): [`LOW_BAR_RGBA`] below 50 %,
    /// [`CRITICAL_BAR_RGBA`] below 25 %, else [`HireablesLayout::party_bar_colors`].
    pub fn bar_colors_for_life(&self, life_percent: Option<u16>) -> Option<BarColors> {
        let mut colors = self.party_bar_colors()?;
        colors.fill = life_fill(life_percent).unwrap_or(colors.fill);
        Some(colors)
    }

    /// Returns a copy whose top-row second set (hireling + summons) is shifted right by `dx` layout units
    /// (for example [`FPS_CLEARANCE_X`] while `/fps` is displayed). First-set party allies stay at `origin`.
    pub fn with_second_set_x_shift(&self, dx: f32) -> Self {
        let mut out = self.clone();
        if let Some((origin, step)) = out.second_set {
            out.second_set = Some(([origin[0] + dx, origin[1]], step));
        } else {
            out.origin[0] += dx;
        }
        out
    }

    /// The origin of `slot` in layout units.
    pub fn slot_units(&self, slot: Slot) -> [f32; 2] {
        let (origin, step, n) = match (slot, self.second_set) {
            (Slot::Second(n), Some((origin, step))) => (origin, step, n),
            (Slot::First(n) | Slot::Second(n), _) => (self.origin, self.next_offset, n),
        };
        let n = n as f32;
        [origin[0] + n * step[0], origin[1] + n * step[1]]
    }

    /// The origin of `slot` in output pixels.
    pub fn slot_origin(&self, slot: Slot, anchor_px: impl Fn([f32; 2]) -> [f32; 2]) -> [f32; 2] {
        anchor_px(self.slot_units(slot))
    }

    /// Entry origin of entry `index` of the first set, in output pixels.
    pub fn entry_origin(&self, index: usize, anchor_px: impl Fn([f32; 2]) -> [f32; 2]) -> [f32; 2] {
        self.slot_origin(Slot::First(index), anchor_px)
    }

    /// The bar of entry `index` of the first set for a fill `fraction` (0..=1), in output pixels.
    pub fn geometry(&self, index: usize, fraction: f32, anchor_px: impl Fn([f32; 2]) -> [f32; 2], scale: f32) -> BarGeometry {
        self.geometry_at(self.entry_origin(index, anchor_px), fraction, scale)
    }

    /// The bar of an entry at output origin `o` for a fill `fraction` (0..=1), in output pixels.
    pub fn geometry_at(&self, o: [f32; 2], fraction: f32, scale: f32) -> BarGeometry {
        let r = self.bar.rect;
        let bar = Rect::new(o[0] + r.x * scale, o[1] + r.y * scale, r.w * scale, r.h * scale);
        BarGeometry { bar, fill: Rect { w: bar.w * fraction.clamp(0., 1.), ..bar } }
    }

    /// The portrait of entry `index` for a sprite of `size` (sprite pixels = layout units), in output pixels.
    pub fn portrait(&self, index: usize, size: [f32; 2], anchor_px: impl Fn([f32; 2]) -> [f32; 2], scale: f32) -> Rect {
        let o = self.entry_origin(index, anchor_px);
        Rect::new(o[0], o[1], size[0] * scale, size[1] * scale)
    }

    /// Opacities (portrait, bar fill, bar back) of the module note's HYPOTHESIS.
    pub fn opacities(&self) -> [f32; 3] {
        let base = self.base_transparency.unwrap_or(1.);
        [base, self.bar.transparency.unwrap_or(1.) * base, self.bar.background_transparency.unwrap_or(1.) * base]
    }
}

/// The low-life fill colour of a 0x7F percentage (module note); None: the full-life colour.
pub fn life_fill(life_percent: Option<u16>) -> Option<[f32; 4]> {
    match life_percent? {
        p if p < 25 => Some(CRITICAL_BAR_RGBA),
        p if p < 50 => Some(LOW_BAR_RGBA),
        _ => None,
    }
}

/// Bar fill of a 0x7F life percentage (module note): percent / 100, clamped.
pub fn life_fraction(percent: Option<u16>) -> Option<f32> {
    percent.map(|p| (f32::from(p) / 100.).clamp(0., 1.))
}

/// The sheet name of a pettype party icon (`act2hireableicon` -> `hireables/act2hireableicon`).
pub fn icon_sheet(icon: &str) -> String {
    format!("{ICON_DIR}/{}", icon.to_ascii_lowercase())
}

/// The hireling entry as the product knows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HireablesFrame<'a> {
    /// The local player has a published hireling.
    pub present: bool,
    /// Installed `pettype.txt` `hireable` `drawhp`.
    pub draw_hp: bool,
    /// The last 0x7F life percentage of the hireling.
    pub life_percent: Option<u16>,
    /// The pettype party icon name of its class (`micon#` / `baseicon`).
    pub icon: Option<&'a str>,
    /// The hireling's localized name.
    pub name: Option<&'a str>,
}

/// What [`HireablesFrame::draw`] placed, in output pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawnEntry {
    pub portrait: Option<Rect>,
    pub bar: Option<BarGeometry>,
    /// The drawn name's glyph bounds (`Ui::text_bounds`, the shadow's included); None: no name drawn.
    pub name: Option<Rect>,
}

impl HireablesFrame<'_> {
    /// The bar fill when the entry has a bar (module rules): a published hireling, `drawhp` and a 0x7F percentage.
    pub fn fill_fraction(&self) -> Option<f32> {
        life_fraction(self.life_percent).filter(|_| self.present && self.draw_hp)
    }

    /// The bar geometry of the hireling entry when it has one.
    pub fn bar(&self, ui: &Ui<'_>, layout: &HireablesLayout) -> Option<BarGeometry> {
        let fraction = self.fill_fraction()?;
        Some(layout.geometry(0, fraction, |off| ui.anchored([0., 0.], off), ui.scale))
    }

    /// Draws the portrait, the bar and the name (module rules) and returns what was placed.
    pub fn draw(&self, ui: &mut Ui<'_>, layout: &HireablesLayout) -> DrawnEntry {
        self.draw_with(ui, layout, layout.bar_colors_for_life(self.life_percent))
    }

    /// [`HireablesFrame::draw`] with the bar colours given (`None`: the sprite bar).
    pub fn draw_with(&self, ui: &mut Ui<'_>, layout: &HireablesLayout, colors: Option<BarColors>) -> DrawnEntry {
        self.draw_at(ui, layout, colors, 0)
    }

    /// [`HireablesFrame::draw_with`] at first-set entry `index`.
    pub fn draw_at(&self, ui: &mut Ui<'_>, layout: &HireablesLayout, colors: Option<BarColors>, index: usize) -> DrawnEntry {
        self.draw_in(ui, layout, colors, Slot::First(index))
    }

    /// [`HireablesFrame::draw_with`] at `slot` (module note: the own hireling in `Slot::Second(0)`).
    pub fn draw_in(&self, ui: &mut Ui<'_>, layout: &HireablesLayout, colors: Option<BarColors>, slot: Slot) -> DrawnEntry {
        self.draw_in_tinted(ui, layout, colors, slot, false)
    }

    /// [`HireablesFrame::draw_in`] with optional green portrait tint when the unit has confirmed `STATE_POISON`.
    pub fn draw_in_tinted(
        &self,
        ui: &mut Ui<'_>,
        layout: &HireablesLayout,
        colors: Option<BarColors>,
        slot: Slot,
        poisoned: bool,
    ) -> DrawnEntry {
        let mut out = DrawnEntry::default();
        if !self.present {
            return out;
        }
        let [portrait_a, fill_a, back_a] = layout.opacities();
        let o = layout.slot_origin(slot, |off| ui.anchored([0., 0.], off));
        let icon = self.icon.and_then(|i| ui.sheet(&icon_sheet(i)));
        if let Some(s) = &icon {
            let r = Rect::new(o[0], o[1], s.frame_w as f32 * ui.scale, s.h as f32 * ui.scale);
            ui.image_in(s, 0, r, portrait_tint(poisoned, portrait_a));
            out.portrait = Some(r);
        }
        if let Some(g) = self.fill_fraction().map(|f| layout.geometry_at(o, f, ui.scale)) {
            let fraction = self.fill_fraction().unwrap_or(0.);
            if let Some(c) = colors { // The measured retail bar colour
                ui.fill(g.bar, c.background);
                if g.fill.w > 0. {
                    ui.fill(g.fill, c.fill);
                }
                out.bar = Some(g);
            } else if let (Some(back), Some(fill)) = (ui.sheet(BAR_BACK_SPRITE), ui.sheet(BAR_SPRITE)) {
                ui.image_in(&back, 0, g.bar, [1., 1., 1., back_a]);
                if g.fill.w > 0. {
                    let part = [0., 0., fill.frame_w as f32 * fraction, fill.h as f32];
                    ui.image_part(&fill, 0, part, g.fill, [1., 1., 1., fill_a]);
                }
                out.bar = Some(g);
            }
        }
        // The name box is anchored to the portrait, so it needs the portrait's size.
        if let (Some(n), Some(text), Some(s)) = (layout.name.as_ref(), self.name.filter(|t| !t.is_empty()), &icon) {
            let at = [o[0] + n.anchor[0] * s.frame_w as f32 * ui.scale, o[1] + n.anchor[1] * s.h as f32 * ui.scale];
            out.name = ui.text_bounds(text, &n.style, Rect::new(at[0], at[1], 0., 0.));
        }
        out
    }
}

#[cfg(test)]
mod tests;
