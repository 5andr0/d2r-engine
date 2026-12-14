//! Text entry for the realm screens: the installed `InputTextBoxWidget`, `MaskedInputTextBoxWidget` and
//! `AutocompleteInputTextBoxWidget`.
//!
//! SOURCE (installed layouts, 3.3.93847 frozen host):
//! - `creategamepanelhd.json`: `GameNameInput` and `DescriptionInput` (`InputTextBoxWidget`, `maxStringLength` 15 and
//!   31) and `PasswordInput` (`MaskedInputTextBoxWidget`, 15); `canInsertNewlines` false; `navigation.next` /
//!   `previous` name the neighbour fields; `onReturnInputMessage` is the panel's create message.
//! - `joingamepanelhd.json`: `NameInput`, `PasswordInput` (15) and `SearchInput` (15).
//! - `charactercreatepanelhd.json`: `InputText` (15, `alwaysAcceptsKeyInput`).
//! - `lobbychatpanelhd.json`: the chat line is an `AutocompleteInputTextBoxWidget`.
//!
//! Behaviour:
//! - The text is Latin-1 (the realm protocol's encoding): printable characters U+0020..U+007E and U+00A0..U+00FF.
//!   Control characters, U+007F..U+009F and everything above U+00FF are refused. There is no IME.
//! - `maxStringLength` counts characters. A field refuses input beyond it.
//! - A field may restrict its characters further ([`Charset`]): character names follow the realm rule (letters,
//!   then letters, `-`, `_` or `.`; PvPGN `d2char_check_charname`, open-source server implementation; the public rule,
//!   Arreat Summit realm FAQ https://classic.battle.net/diablo2exp/faq/realms.shtml, names letters with one `-` or `_`).
//! - The caret moves with Left, Right, Home and End; Backspace and Delete remove one character.
//! - Masked fields draw one `*` per character and never hand the text to anything but their owner.
//! - Autocomplete offers the first candidate that starts with the typed text (case-insensitive) and is longer.
//!   Tab accepts it. The rest of the candidate is drawn after the caret in the hint colour.
//!
//! HYPOTHESIS: the caret is a bar after the character before it, blinking 0.5 s on and 0.5 s off (the Bestiary
//! search box rule of this crate). The original's caret art and blink rate are not in the layouts.
//! UNRESOLVED: selection with Shift and the mouse, copy and paste, and the original's text scrolling.

use crate::draw::Rect;
use crate::text::{HAlign, Style, VAlign};
use crate::ui::Ui;

/// One key for a focused field, in the order the window received it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKey {
    Char(char),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    /// list keys; fields ignore them
    Up,
    Down,
    Tab,
    /// Shift+Tab: the `navigation.previous` field.
    BackTab,
    Enter,
    Escape,
}

/// What a key asks the owner to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEvent {
    /// Enter: the field's `onReturnInputMessage`.
    Submit,
    /// Tab without an autocomplete candidate: `navigation.next`.
    Next,
    /// Shift+Tab: `navigation.previous`.
    Previous,
    Escape,
}

/// Characters a field accepts on top of the Latin-1 rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Charset {
    #[default]
    Latin1,
    /// A character name: a letter first, then letters, `-`, `_` or `.` (PvPGN `d2char_check_charname`).
    CharacterName,
    /// Digits only (`NumericInputTextBoxWidget`).
    Digits,
}

/// True for the characters the realm protocol can carry in its Latin-1 strings.
pub fn is_latin1_printable(c: char) -> bool {
    matches!(c as u32, 0x20..=0x7E | 0xA0..=0xFF)
}

#[derive(Clone, Debug, Default)]
pub struct TextInput {
    text: String,
    /// caret position in characters
    caret: usize,
    pub max_chars: usize,
    pub masked: bool,
    pub charset: Charset,
    blink: f32,
}

impl TextInput {
    pub fn new(max_chars: usize, masked: bool) -> Self {
        Self { max_chars, masked, ..Self::default() }
    }

    pub fn with_charset(mut self, charset: Charset) -> Self {
        self.charset = charset;
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Replaces the text (filtered and cut like typed input) and puts the caret at its end.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.caret = 0;
        for c in text.chars() {
            self.insert(c);
        }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
    }

    fn accepts(&self, c: char) -> bool {
        if !is_latin1_printable(c) {
            return false;
        }
        match self.charset {
            Charset::Latin1 => true,
            Charset::Digits => c.is_ascii_digit(),
            Charset::CharacterName => {
                if self.caret == 0 {
                    c.is_ascii_alphabetic()
                } else {
                    c.is_ascii_alphabetic() || matches!(c, '-' | '_' | '.')
                }
            }
        }
    }

    fn byte_at(&self, chars: usize) -> usize {
        self.text.char_indices().nth(chars).map_or(self.text.len(), |(i, _)| i)
    }

    /// Inserts one character at the caret; false when the field refuses it.
    pub fn insert(&mut self, c: char) -> bool {
        if self.len() >= self.max_chars || !self.accepts(c) {
            return false;
        }
        let at = self.byte_at(self.caret);
        self.text.insert(at, c);
        self.caret += 1;
        self.blink = 0.;
        true
    }

    /// The first candidate that extends the text (case-insensitive prefix), if any.
    pub fn completion<'c>(&self, candidates: &[&'c str]) -> Option<&'c str> {
        if self.text.is_empty() {
            return None;
        }
        let typed = self.text.to_lowercase();
        candidates.iter().copied().find(|c| c.chars().count() > self.len() && c.to_lowercase().starts_with(&typed))
    }

    /// Applies one key. `candidates` are the autocomplete words (empty for plain and masked fields).
    pub fn apply(&mut self, key: TextKey, candidates: &[&str]) -> Option<TextEvent> {
        self.blink = 0.;
        match key {
            TextKey::Char(c) => {
                self.insert(c);
            }
            TextKey::Backspace => {
                if self.caret > 0 {
                    self.caret -= 1;
                    let at = self.byte_at(self.caret);
                    self.text.remove(at);
                }
            }
            TextKey::Delete => {
                if self.caret < self.len() {
                    let at = self.byte_at(self.caret);
                    self.text.remove(at);
                }
            }
            TextKey::Left => self.caret = self.caret.saturating_sub(1),
            TextKey::Right => self.caret = (self.caret + 1).min(self.len()),
            TextKey::Home => self.caret = 0,
            TextKey::End => self.caret = self.len(),
            TextKey::Up | TextKey::Down => {}
            TextKey::Tab => match self.completion(candidates).map(str::to_string) {
                Some(word) => self.set_text(&word),
                None => return Some(TextEvent::Next),
            },
            TextKey::BackTab => return Some(TextEvent::Previous),
            TextKey::Enter => return Some(TextEvent::Submit),
            TextKey::Escape => return Some(TextEvent::Escape),
        }
        None
    }

    /// What the field shows: the text, or one `*` per character when masked.
    pub fn shown(&self) -> String {
        if self.masked { "*".repeat(self.len()) } else { self.text.clone() }
    }

    /// Draws the text left-aligned and vertically centred in `area`, the caret when `focused`, and the rest of an
    /// autocomplete candidate in `hint` colour.
    pub fn draw(&mut self, ui: &mut Ui<'_>, area: Rect, style: &Style, focused: bool, hint: [f32; 4], candidates: &[&str]) {
        let style = style.clone().align(HAlign::Left, VAlign::Center);
        let shown = self.shown();
        let before: String = shown.chars().take(self.caret).collect();
        let caret_x = ui.text_width(&before, &style);
        let full = ui.text_width(&shown, &style);
        let caret_w = ui.px(3.).max(1.);
        // keep the caret inside the field: scroll the text left when it would leave the right edge
        let overflow = (caret_x + ui.px(3.) + caret_w - area.w).max(0.);
        ui.push_clip(area);
        let origin = area.x - overflow;
        if !shown.is_empty() {
            ui.text(&shown, &style, Rect::new(origin, area.y, full + area.w, area.h));
        }
        if focused && !self.masked {
            if let Some(word) = self.completion(candidates) {
                let rest: String = word.chars().skip(self.len()).collect();
                let ghost = style.clone().color(hint);
                ui.text(&rest, &ghost, Rect::new(origin + full, area.y, area.w, area.h));
            }
        }
        if focused {
            if self.blink < 0.5 {
                let h = area.h * 0.55;
                ui.fill(Rect::new(origin + caret_x + ui.px(3.), area.y + (area.h - h) * 0.5, caret_w, h), style.color);
            }
            self.blink = (self.blink + ui.input.dt).rem_euclid(1.);
        }
        ui.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(field: &mut TextInput, s: &str) {
        for c in s.chars() {
            field.apply(TextKey::Char(c), &[]);
        }
    }

    #[test]
    fn length_limit_and_latin1() {
        let mut f = TextInput::new(15, false);
        typed(&mut f, "0123456789abcdefgh");
        assert_eq!(f.text(), "0123456789abcde");
        let mut f = TextInput::new(31, false);
        typed(&mut f, "Grüße\u{0141}\u{7f}\u{9f}\u{a0}é\n\t");
        assert_eq!(f.text(), "Grüße\u{a0}é");
    }

    #[test]
    fn caret_editing() {
        let mut f = TextInput::new(15, false);
        typed(&mut f, "acd");
        f.apply(TextKey::Left, &[]);
        f.apply(TextKey::Left, &[]);
        typed(&mut f, "b");
        assert_eq!((f.text(), f.caret()), ("abcd", 2));
        f.apply(TextKey::Delete, &[]);
        assert_eq!(f.text(), "abd");
        f.apply(TextKey::Backspace, &[]);
        assert_eq!((f.text(), f.caret()), ("ad", 1));
        f.apply(TextKey::Home, &[]);
        f.apply(TextKey::Backspace, &[]);
        assert_eq!((f.text(), f.caret()), ("ad", 0));
        f.apply(TextKey::End, &[]);
        f.apply(TextKey::Right, &[]);
        assert_eq!(f.caret(), 2);
        assert_eq!(f.apply(TextKey::Enter, &[]), Some(TextEvent::Submit));
        assert_eq!(f.apply(TextKey::Escape, &[]), Some(TextEvent::Escape));
        assert_eq!(f.apply(TextKey::BackTab, &[]), Some(TextEvent::Previous));
    }

    #[test]
    fn masked_field_shows_stars_only() {
        let mut f = TextInput::new(15, true);
        typed(&mut f, "secret");
        assert_eq!(f.shown(), "******");
        assert_eq!(f.text(), "secret");
    }

    #[test]
    fn character_names_follow_the_realm_rule() {
        let mut f = TextInput::new(15, false).with_charset(Charset::CharacterName);
        typed(&mut f, "-1Ab_c.d e9");
        assert_eq!(f.text(), "Ab_c.de");
        let mut f = TextInput::new(2, false).with_charset(Charset::Digits);
        typed(&mut f, "a8x12");
        assert_eq!(f.text(), "81");
    }

    #[test]
    fn autocomplete_accepts_with_tab() {
        let words = ["Sorceress", "sorcerer", "Paladin"];
        let mut f = TextInput::new(15, false);
        assert_eq!(f.apply(TextKey::Tab, &words), Some(TextEvent::Next));
        typed(&mut f, "sor");
        assert_eq!(f.completion(&words), Some("Sorceress"));
        assert_eq!(f.apply(TextKey::Tab, &words), None);
        assert_eq!((f.text(), f.caret()), ("Sorceress", 9));
        // nothing longer left: Tab moves on
        assert_eq!(f.apply(TextKey::Tab, &words), Some(TextEvent::Next));
    }
}
