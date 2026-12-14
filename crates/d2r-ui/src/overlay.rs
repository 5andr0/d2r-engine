//! ui overlay: which panel is open, keyboard routing, one draw list per frame.
//!
//! Screens: closed -> (Esc) pause menu -> (Options) options window -> (close X / Esc) pause menu.
//! HYPOTHESIS: the options window replaces the pause menu on screen (`PanelManager:OpenPanel`;
//! the settings panel brings its own full-screen black `[0,0,0,0.7]`, SOURCE) and closing it
//! returns to the pause menu.
use crate::assets::{Assets, Files};
use crate::draw::DrawList;
use crate::options::{self, Options};
use crate::pause;
use crate::text::Fonts;
use crate::ui::{Input, Ui, UiState};

pub const VK_RETURN: usize = 0x0D;
pub const VK_ESCAPE: usize = 0x1B;
pub const VK_UP: usize = 0x26;
pub const VK_DOWN: usize = 0x28;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Closed,
    Pause,
    Options,
    /// The Bestiary page
    Bestiary,
}

pub struct FrameOut {
    pub list: DrawList,
    /// UI sound names (SOURCE names) to hand to the audio side
    pub sounds: Vec<String>,
    /// the cursor / click belonged to the overlay this frame (the game must not see it)
    pub consumed: bool,
}

pub struct Overlay {
    pub assets: Assets,
    pub fonts: Fonts,
    st: UiState,
    /// Keep the gameplay HUD from clearing an active Options button between press and release.
    custom_st: Option<UiState>,
    pub screen: Screen,
    focus: usize,
    focus_init: bool,
    keys: Vec<usize>,
    quit: bool,
    time: f64,
    /// the left press of this frame was taken by a key capture (widgets must not see it)
    swallow: bool,
    pub options: Options,
    /// The Bestiary page state (tables load on first open)
    pub bestiary: crate::bestiary::Bestiary,
    bestiary_serial: u64, // Lifetime of the audio preview
}

impl Overlay {
    /// `store` None: an options store over memory only (nothing read or written).
    pub fn new(files: Box<dyn Files>, store: Option<options::store::Shared>) -> Result<Self, String> {
        Self::from_assets(Assets::load(files)?, store)
    }

    pub fn from_assets(assets: Assets, store: Option<options::store::Shared>) -> Result<Self, String> {
        crate::cinematic_chrome::preload(&assets);
        let _ = assets.prefetch_sheets(crate::bestiary::PREFETCH_SHEETS);
        let fonts = Fonts::new(&assets)?;
        let options = store.map(Options::new).unwrap_or_else(Options::in_memory);
        Ok(Overlay { assets, fonts, st: UiState::default(), custom_st: None, screen: Screen::Closed, focus: 0, focus_init: false, keys: Vec::new(), quit: false, time: 0., swallow: false, options, bestiary: Default::default(), bestiary_serial: 0 })
    }

    /// The game is frozen while any panel is open (as the single-player game's pause menu).
    pub fn paused(&self) -> bool {
        self.screen != Screen::Closed
    }

    /// An open dropdown can cover the preview and owns the next press.
    pub fn bestiary_drag_view(&self) -> Option<crate::bestiary::PreviewViewport> {
        if self.screen == Screen::Bestiary && self.st.open_dropdown.is_none() && self.bestiary.can_drag_preview() {
            self.bestiary.preview_request().map(crate::bestiary::PreviewRequest::viewport)
        } else {
            None
        }
    }

    /// Effective Sound / Music (0-100) and whether a panel is open: the values the audio side gets every
    /// frame ([`crate::audio::AudioSeam`]).
    pub fn audio_state(&self) -> (i32, i32, bool) {
        (self.options.volume(options::store::ids::SOUND), self.options.volume(options::store::ids::MUSIC), self.paused())
    }

    /// Changes only on a Bestiary entry or exit, including a close and reopen within one frame.
    pub fn bestiary_serial(&self) -> u64 {
        self.bestiary_serial
    }

    /// The menu's focused row once the menu has drawn since its last open from the game (None
    /// before: the next frame starts on `pause::default_focus`). Keyboard scripts choose rows from it.
    pub fn pause_focus(&self) -> Option<usize> {
        self.focus_init.then_some(self.focus)
    }

    /// Reset slider drag, hover, tooltip, scroll and pending click/key state cleanly when
    /// closing or switching Options/Pause/Bestiary screens (`D2R_OPTIONS_CLEAN_CLOSE=0` disables).
    pub fn options_clean_close_on() -> bool {
        std::env::var("D2R_OPTIONS_CLEAN_CLOSE").map_or(true, |v| v.trim() != "0")
    }

    /// Inspect `(active, hovered, tip, scroll_len)` on the overlay widget state.
    pub fn interaction_state(&self) -> (bool, bool, bool, usize) {
        (self.st.active.is_some(), self.st.hovered.is_some(), self.st.tip.is_some(), self.st.scroll.len())
    }

    /// Seed active slider drag and tooltip state for live Esc clean-close verification.
    pub fn seed_slider_state_for_test(&mut self) {
        let fake_slider = crate::ui::id(&["options", "audio.sound"]);
        self.st.active = Some(fake_slider);
        self.st.hovered = Some(fake_slider);
        self.st.tip = Some((fake_slider, 1.0));
        self.st.scroll.insert(crate::ui::id(&["options", "scroll"]), 120.0);
    }

    pub fn open(&mut self, s: Screen) {
        let prev = self.screen;
        if s == Screen::Pause && self.screen == Screen::Closed {
            self.focus_init = false;
        }
        if s == Screen::Options {
            self.options.begin_edit();
        }
        let was_bestiary = self.screen == Screen::Bestiary;
        let opens_bestiary = s == Screen::Bestiary;
        if was_bestiary != opens_bestiary {
            self.bestiary_serial += 1; // Retire the previous preview lifetime
            if opens_bestiary {
                self.bestiary.open_fullscreen();
            } else {
                self.bestiary.close();
            }
        }
        self.screen = s;
        self.st.open_dropdown = None;
        if prev != s && Self::options_clean_close_on() {
            self.st.clear_overlay_interaction();
            if prev == Screen::Options {
                self.st.scroll.clear();
                self.keys.clear();
            }
            if prev != Screen::Closed {
                self.swallow = true;
            }
        }
    }

    /// A key press from the real keyboard. Returns true when the overlay used it (the game must
    /// not see it). Esc: closed -> pause, pause -> closed, options -> pause (or cancels a pending
    /// key capture in the Controls tab).
    pub fn key(&mut self, vk: usize) -> bool {
        if self.screen == Screen::Options && self.options.capturing() {
            self.options.capture_key(crate::bindings::Input::Key(vk as u16));
            return true;
        }
        match (self.screen, vk) {
            (Screen::Closed, VK_ESCAPE) => {
                self.open(Screen::Pause);
                true
            }
            (Screen::Closed, _) => false,
            (Screen::Pause, VK_ESCAPE) => {
                self.open(Screen::Closed);
                true
            }
            (Screen::Options, VK_ESCAPE) => {
                if self.st.open_dropdown.take().is_none() {
                    self.close_options();
                }
                true
            }
            // Dismiss the top Bestiary layer before leaving the menu.
            (Screen::Bestiary, VK_ESCAPE) => {
                if self.st.open_dropdown.take().is_none() {
                    let bestiary_ux = std::env::var("D2R_BESTIARY_ORBIT_UX").map_or(true, |v| v.trim() != "0");
                    if bestiary_ux && self.bestiary.escape_focused_search() {
                        self.st.active = None;
                    } else if self.bestiary.escape_cinematic() {
                        self.st.active = None;
                    } else {
                        self.open(Screen::Pause);
                    }
                }
                true
            }
            _ => {
                self.keys.push(vk);
                true
            }
        }
    }

    /// A mouse button press or wheel notch (output pixels `cursor`, output size `w` x `h`).
    /// While a Controls cell waits it binds; a right press on a key cell clears it (HYPOTHESIS).
    pub fn mouse_input(&mut self, i: crate::bindings::Input, cursor: [f32; 2], w: u32, h: u32) -> bool {
        if self.screen != Screen::Options {
            return false;
        }
        if self.options.capturing() {
            self.options.capture_key(i);
            if i == crate::bindings::Input::Mouse(1) {
                self.swallow = true;
            }
            return true;
        }
        if i == crate::bindings::Input::Mouse(2) {
            let s = h as f32 / crate::ui::LAYOUT_HEIGHT;
            let off = options::keys_scroll(&self.st);
            return options::right_click(s, w as f32, &mut self.options, cursor, off, &self.assets);
        }
        false
    }

    fn close_options(&mut self) {
        self.options.discard();
        self.open(Screen::Pause);
    }

    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    /// One frame drawn by `f` with this overlay's assets and fonts (previews, demos).
    pub fn custom(&mut self, input: &Input, w: u32, h: u32, f: impl FnOnce(&mut Ui)) -> FrameOut {
        let state = if self.options.client_hosted() { // Also a hosted client window
            self.custom_st.get_or_insert_with(UiState::default)
        } else {
            &mut self.st
        };
        let mut ui = Ui::new(&self.assets, &mut self.fonts, input, state, w, h);
        f(&mut ui);
        let (list, sounds, consumed) = ui.finish();
        FrameOut { list, sounds, consumed }
    }

    /// Gameplay page rows the overlay draws itself: Large Font Mode (the profile) and Show Clock (the clock text).
    fn gameplay_rows(&mut self) -> Option<String> {
        let (large, clock) = {
            let s = self.options.store.read().unwrap_or_else(|e| e.into_inner());
            (s.get_bool(options::store::gameplay::ids::LARGE_FONT), s.get_bool(options::store::gameplay::ids::SHOW_CLOCK))
        };
        if !self.options.client_hosted() { // A hosted client sets Large Font Mode at its start (cached panel layouts)
            self.assets.set_large_font(large);
        }
        clock.then(|| {
            let fmt = self.assets.strings.get(crate::hud::CLOCK_FORMAT_KEY).cloned().unwrap_or_default();
            let (h, m) = crate::hud::local_hm();
            crate::hud::format_time(&fmt, h, m)
        })
    }

    pub fn frame(&mut self, input: &Input, w: u32, h: u32) -> FrameOut {
        self.time += input.dt as f64;
        let keys = std::mem::take(&mut self.keys);
        let clock = self.gameplay_rows();
        if self.screen == Screen::Closed {
            let Some(c) = clock else { return FrameOut { list: DrawList::new(), sounds: Vec::new(), consumed: false } };
            // HUD only: no widget, the game keeps the cursor
            let idle = Input { cursor: [-1., -1.], down: false, pressed: false, released: false, wheel: 0, dt: input.dt };
            let mut ui = Ui::new(&self.assets, &mut self.fonts, &idle, &mut self.st, w, h);
            crate::hud::clock(&mut ui, &c);
            let (list, sounds, _) = ui.finish();
            return FrameOut { list, sounds, consumed: false };
        }
        let time = self.time;
        let mut inp = input.clone();
        if self.swallow {
            inp.pressed = false;
            inp.down = false;
            inp.released = false;
            self.swallow = input.down;
        }
        if self.options.capturing() {
            inp.wheel = 0;
        }
        let input = &inp;
        let mut ui = Ui::new(&self.assets, &mut self.fonts, input, &mut self.st, w, h);
        if let Some(c) = &clock {
            // under the open panel (HYPOTHESIS: the HUD stays drawn beneath the game's menus)
            crate::hud::clock(&mut ui, c);
        }
        let mut next = self.screen;
        match self.screen {
            Screen::Pause => {
                if !self.focus_init {
                    self.focus = pause::default_focus(&ui);
                    self.focus_init = true;
                }
                let n = pause::all_rows(&ui).len().max(1);
                let enabled: Vec<bool> = pause::all_rows(&ui).iter().map(|r| pause::action_of(&r.message).is_some()).collect();
                let mut activate = false;
                for k in &keys {
                    match *k {
                        VK_UP | VK_DOWN => {
                            // generateFocusLinks: up / down through the enabled rows (wrap: HYPOTHESIS)
                            let d = if *k == VK_UP { n - 1 } else { 1 };
                            for _ in 0..n {
                                self.focus = (self.focus + d) % n;
                                if enabled.get(self.focus).copied().unwrap_or(false) {
                                    break;
                                }
                            }
                        }
                        VK_RETURN => activate = true,
                        _ => {}
                    }
                }
                match pause::draw(&mut ui, &mut self.focus, activate, time, true) {
                    pause::Action::Options => next = Screen::Options,
                    pause::Action::Exit => self.quit = true,
                    pause::Action::Close => next = Screen::Closed,
                    pause::Action::Bestiary => next = Screen::Bestiary,
                    pause::Action::None => {}
                }
            }
            Screen::Options => match options::draw(&mut ui, &mut self.options, &keys) {
                options::Action::Close => next = Screen::Pause,
                options::Action::None => {}
            },
            // The Bestiary page
            Screen::Bestiary => {
                if crate::bestiary::draw(&mut ui, &mut self.bestiary, &keys) == crate::bestiary::Action::Close {
                    next = Screen::Pause;
                }
            }
            Screen::Closed => {}
        }
        let (list, sounds, consumed) = ui.finish();
        if next != self.screen {
            if next == Screen::Pause && self.screen == Screen::Options {
                self.options.discard();
            }
            self.open(next); // Share the Bestiary lifecycle with keyboard and script actions
        }
        // any open panel takes the cursor: the game sees no clicks while paused
        FrameOut { list, sounds, consumed: consumed || self.screen != Screen::Closed }
    }

    pub fn glyphs(&self) -> &crate::text::Atlas {
        &self.fonts.atlas
    }
}

#[cfg(test)]
mod bestiary_escape_tests {
    use crate::bestiary::Bestiary;

    #[test]
    fn bestiary_escape_clears_search_and_isolates_hotkeys() {
        let mut b = Bestiary::default();
        b.search = "fallen".into();
        b.set_search_focused(true);
        assert!(b.search_focused());
        // First Esc while search is focused clears active search text and blurs focus.
        assert!(b.escape_focused_search());
        assert!(b.search.is_empty());
        assert!(!b.search_focused());
        // Second Esc returns false so Overlay dismisses Cinematic drawer or returns cleanly to Pause Menu.
        assert!(!b.escape_focused_search());
    }

    #[test]
    fn options_clean_close_resets_slider_drag_hover_tip_and_scroll() {
        use crate::ui::{id, UiState};

        let mut st = UiState::default();
        let slider = id(&["options", "audio.sound"]);
        let scroll_box = id(&["options", "scroll"]);
        st.active = Some(slider);
        st.hovered = Some(slider);
        st.open_dropdown = Some(id(&["options", "drop"]));
        st.tip = Some((slider, 4.2));
        st.grab = 14.0;
        st.repeat = 0.25;
        st.set_slider_sample_for_test(Some((slider, 512.0)));
        st.scroll.insert(scroll_box, 180.0);

        st.clear_overlay_interaction();
        assert_eq!(st.active, None);
        assert_eq!(st.hovered, None);
        assert_eq!(st.open_dropdown, None);
        assert_eq!(st.tip, None);
        assert_eq!(st.grab, 0.0);
        assert_eq!(st.repeat, 0.0);
        assert!(!st.has_slider_sample_for_test());
        // Scroll clearing happens specifically when leaving Screen::Options in Overlay::open.
        st.scroll.clear();
        assert!(st.scroll.is_empty());
    }
}

#[cfg(test)]
mod loot_controls;
