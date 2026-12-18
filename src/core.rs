//! Platform-independent text preparation, US key planning, and cancellable delivery.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub preview_before_typing: bool,
    pub remove_final_return: bool,
    pub character_delay_ms: u64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            preview_before_typing: true,
            remove_final_return: false,
            character_delay_ms: 20,
        }
    }
}

pub fn prepare_text(text: &str, remove_final_return: bool) -> String {
    let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
    if remove_final_return && text.ends_with('\n') {
        text.pop();
    }
    text
}

/// Physical keys use USB HID usages, NOT OS-specific virtual keycodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Physical(u16),
    Unicode(char),
}
pub const SHIFT: Key = Key::Physical(0xe1);

pub fn stroke(c: char) -> (Key, bool) {
    if c.is_ascii_alphabetic() {
        return (
            Key::Physical(4 + c.to_ascii_lowercase() as u16 - 'a' as u16),
            c.is_ascii_uppercase(),
        );
    }
    let plain = "1234567890-=[]\\;\'`,./";
    let shifted = "!@#$%^&*()_+{}|:\"~<>?";
    let usages = [
        30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 45, 46, 47, 48, 49, 51, 52, 53, 54, 55, 56,
    ];
    if let Some(i) = plain.chars().position(|k| k == c) {
        return (Key::Physical(usages[i]), false);
    }
    if let Some(i) = shifted.chars().position(|k| k == c) {
        return (Key::Physical(usages[i]), true);
    }
    match c {
        ' ' => (Key::Physical(44), false),
        '\n' => (Key::Physical(40), false),
        '\t' => (Key::Physical(43), false),
        _ => (Key::Unicode(c), false),
    }
}

pub trait Keyboard {
    fn send(&mut self, key: Key, down: bool) -> Result<()>;
    /// Both target focus and the explicit cancellation flag must still be valid.
    fn should_continue(&self) -> bool;
    fn modifiers_released(&self) -> bool;
    fn pause(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Owns every key we press. Cleanup runs on success, cancellation, error, and unwind.
struct Delivery<'a, K: Keyboard> {
    keyboard: &'a mut K,
    held: Vec<Key>,
}
impl<K: Keyboard> Delivery<'_, K> {
    fn press(&mut self, key: Key) -> Result<()> {
        // Track before posting: a backend may partially deliver before reporting failure.
        self.held.push(key);
        self.keyboard.send(key, true)
    }
    fn release(&mut self, key: Key) -> Result<()> {
        self.keyboard.send(key, false)?;
        if let Some(i) = self.held.iter().rposition(|k| *k == key) {
            self.held.remove(i);
        }
        Ok(())
    }
    fn check(&self) -> Result<()> {
        if !self.keyboard.should_continue() {
            bail!("Typing stopped: cancelled or target window lost focus");
        }
        Ok(())
    }
    fn transition_pause(&self) {
        self.keyboard.pause(Duration::from_millis(10));
    }
}
impl<K: Keyboard> Drop for Delivery<'_, K> {
    fn drop(&mut self) {
        for key in self.held.iter().rev() {
            let _ = self.keyboard.send(*key, false);
        }
    }
}

pub fn type_text(keyboard: &mut impl Keyboard, text: &str, delay_ms: u64) -> Result<()> {
    let mut delivery = Delivery {
        keyboard,
        held: Vec::new(),
    };
    // Never start while Ctrl/Alt/Shift/Cmd from the trigger is physically held.
    for _ in 0..300 {
        delivery.check()?;
        if delivery.keyboard.modifiers_released() {
            break;
        }
        delivery.transition_pause();
    }
    if !delivery.keyboard.modifiers_released() {
        bail!("Release modifier keys before typing");
    }
    for c in text.chars() {
        delivery.check()?;
        let (key, shifted) = stroke(c);
        if shifted {
            delivery.press(SHIFT)?;
            delivery.transition_pause();
        }
        delivery.check()?;
        delivery.press(key)?;
        delivery.transition_pause();
        // Release an already-pressed key even if focus changed during the delay.
        delivery.release(key)?;
        delivery.transition_pause();
        if shifted {
            delivery.release(SHIFT)?;
            delivery.transition_pause();
        }
        delivery.check()?;
        delivery
            .keyboard
            .pause(Duration::from_millis(delay_ms.clamp(1, 1000)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn normalize_and_remove_exactly_one_return() {
        for ending in ["\r", "\n", "\r\n"] {
            let text = format!("first\r\nsecond\n{ending}");
            assert_eq!(prepare_text(&text, true), "first\nsecond\n");
            assert_eq!(prepare_text(&text, false), "first\nsecond\n\n");
        }
        assert_eq!(prepare_text("\r\n", true), "");
        assert_eq!(prepare_text("text\r\n ", true), "text\n ");
    }
    #[test]
    fn every_printable_ascii_has_a_physical_key() {
        for byte in 32u8..=126 {
            assert!(
                matches!(stroke(byte as char).0, Key::Physical(_)),
                "{}",
                byte as char
            );
        }
        assert_eq!(stroke('\n'), (Key::Physical(40), false));
        assert_eq!(stroke('\t'), (Key::Physical(43), false));
    }
    #[test]
    fn reported_symbols_use_correct_positions() {
        for (c, hid, shift) in [
            ('-', 45, false),
            ('D', 7, true),
            ('d', 7, false),
            ('|', 49, true),
            ('\\', 49, false),
            ('{', 47, true),
            ('[', 47, false),
            ('}', 48, true),
            (']', 48, false),
        ] {
            assert_eq!(stroke(c), (Key::Physical(hid), shift));
        }
        assert_eq!(stroke('🦀'), (Key::Unicode('🦀'), false));
    }
    struct Fake {
        events: Vec<(Key, bool)>,
        stop_after: usize,
        fail_at: Option<usize>,
        panic_at: Option<usize>,
        pauses: Cell<usize>,
        last_pause: Cell<Duration>,
        release_after: Option<usize>,
        modifiers: bool,
    }
    impl Fake {
        fn new() -> Self {
            Self {
                events: vec![],
                stop_after: usize::MAX,
                fail_at: None,
                panic_at: None,
                pauses: Cell::new(0),
                last_pause: Cell::new(Duration::ZERO),
                release_after: None,
                modifiers: true,
            }
        }
    }
    impl Keyboard for Fake {
        fn send(&mut self, key: Key, down: bool) -> Result<()> {
            self.events.push((key, down));
            assert_ne!(
                self.panic_at,
                Some(self.events.len()),
                "simulated backend panic"
            );
            if self.fail_at == Some(self.events.len()) {
                bail!("injection failed");
            }
            Ok(())
        }
        fn should_continue(&self) -> bool {
            self.events.len() < self.stop_after
        }
        fn modifiers_released(&self) -> bool {
            self.modifiers
                || self
                    .release_after
                    .is_some_and(|count| self.pauses.get() >= count)
        }
        fn pause(&self, duration: Duration) {
            self.pauses.set(self.pauses.get() + 1);
            self.last_pause.set(duration);
        }
    }
    #[test]
    fn shift_wraps_key() {
        let mut fake = Fake::new();
        type_text(&mut fake, "D", 20).unwrap();
        assert_eq!(
            fake.events,
            [
                (SHIFT, true),
                (Key::Physical(7), true),
                (Key::Physical(7), false),
                (SHIFT, false)
            ]
        );
    }
    #[test]
    fn focus_loss_after_shift_releases_without_typing() {
        let mut fake = Fake::new();
        fake.stop_after = 1;
        assert!(type_text(&mut fake, "D", 20).is_err());
        assert_eq!(fake.events, [(SHIFT, true), (SHIFT, false)]);
    }
    #[test]
    fn focus_loss_after_key_down_releases_all_keys() {
        let mut fake = Fake::new();
        fake.stop_after = 2;
        assert!(type_text(&mut fake, "DD", 20).is_err());
        assert_eq!(
            fake.events,
            [
                (SHIFT, true),
                (Key::Physical(7), true),
                (Key::Physical(7), false),
                (SHIFT, false)
            ]
        );
    }
    #[test]
    fn failure_releases_all_keys() {
        let mut fake = Fake::new();
        fake.fail_at = Some(2);
        assert!(type_text(&mut fake, "D", 20).is_err());
        assert_eq!(
            fake.events,
            [
                (SHIFT, true),
                (Key::Physical(7), true),
                (Key::Physical(7), false),
                (SHIFT, false)
            ]
        );
    }
    #[test]
    fn cancellation_before_start_sends_nothing() {
        let mut fake = Fake::new();
        fake.stop_after = 0;
        assert!(type_text(&mut fake, "D", 20).is_err());
        assert!(fake.events.is_empty());
    }
    #[test]
    fn held_shortcut_modifiers_block_typing() {
        let mut fake = Fake::new();
        fake.modifiers = false;
        assert!(type_text(&mut fake, "abc", 20).is_err());
        assert!(fake.events.is_empty());
    }
    #[test]
    fn failed_key_release_is_retried_before_shift_cleanup() {
        let mut fake = Fake::new();
        fake.fail_at = Some(3);
        assert!(type_text(&mut fake, "D", 20).is_err());
        assert_eq!(
            fake.events,
            [
                (SHIFT, true),
                (Key::Physical(7), true),
                (Key::Physical(7), false),
                (Key::Physical(7), false),
                (SHIFT, false)
            ]
        );
    }
    #[test]
    fn unwinding_releases_owned_keys() {
        let mut fake = Fake::new();
        fake.panic_at = Some(2);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            type_text(&mut fake, "D", 20)
        }));
        assert!(result.is_err());
        assert_eq!(
            fake.events,
            [
                (SHIFT, true),
                (Key::Physical(7), true),
                (Key::Physical(7), false),
                (SHIFT, false)
            ]
        );
    }
    #[test]
    fn shortcut_release_allows_typing_to_start() {
        let mut fake = Fake::new();
        fake.modifiers = false;
        fake.release_after = Some(2);
        type_text(&mut fake, "a", 20).unwrap();
        assert_eq!(
            fake.events,
            [(Key::Physical(4), true), (Key::Physical(4), false)]
        );
        assert!(fake.pauses.get() >= 2);
    }
    #[test]
    fn supplementary_unicode_is_delivered_as_one_scalar() {
        let mut fake = Fake::new();
        type_text(&mut fake, "🦀", 20).unwrap();
        assert_eq!(
            fake.events,
            [(Key::Unicode('🦀'), true), (Key::Unicode('🦀'), false)]
        );
    }
    #[test]
    fn character_delay_is_bounded_even_for_edited_settings() {
        for (requested, expected) in [(0, 1), (20, 20), (u64::MAX, 1000)] {
            let mut fake = Fake::new();
            type_text(&mut fake, "a", requested).unwrap();
            assert_eq!(fake.last_pause.get(), Duration::from_millis(expected));
        }
    }
    #[test]
    fn old_or_partial_settings_get_safe_defaults() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.preview_before_typing);
        assert_eq!(settings.character_delay_ms, 20);
    }
}
