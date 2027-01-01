//! Keys the user gives to any command (Preferences ▸ Customize keys ▸ Commands).
//!
//! Each command may have one key of the user's choosing besides the one the registry gives it
//! (`pdfcraft_engine::commands`). A key is a [`Chord`]: Ctrl (⌘ on macOS) and Shift with one key, a
//! function key, or one plain letter or symbol. A plain one is only read while nothing has the
//! keyboard (the same rule as the tool keys V, P, S, U and D). What may be bound is checked in
//! [`CommandKeys::set`], so a key can never take over another command's, a tool's or a fixed
//! chord's (copy, paste, Select all, find, zoom).

use std::collections::BTreeMap;

use pdfcraft_engine::commands::{COMMANDS, Shortcut, command};
use serde_json::{Value, json};

use crate::canvas::extra_keys::Bindings;

/// Plain keys that select tools (`app::keys`), which no command may take.
const TOOL_KEYS: [egui::Key; 5] = [egui::Key::V, egui::Key::P, egui::Key::S, egui::Key::U, egui::Key::D];

/// Ctrl (⌘) chords the pages and the clipboard handle themselves, which are not in the registry.
const FIXED_CHORDS: [egui::Key; 14] = [
    egui::Key::A,
    egui::Key::C,
    egui::Key::X,
    egui::Key::V,
    egui::Key::F,
    egui::Key::G,
    egui::Key::Plus,
    egui::Key::Equals,
    egui::Key::Minus,
    egui::Key::Num0,
    egui::Key::Num1,
    egui::Key::Num2,
    egui::Key::OpenBracket,
    egui::Key::CloseBracket,
];

/// The most keys kept from saved settings, which are untrusted.
const MAX_SAVED: usize = 512;

/// One key with the modifiers held for it. Alt is never part of one: AltGr types characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub key: egui::Key,
    /// Ctrl, or ⌘ on macOS.
    pub command: bool,
    pub shift: bool,
}

/// Why a chord could not be given to a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChordError {
    /// Not a key that can start a command: a modifier, Esc, Tab, Enter, Backspace, Delete, Space,
    /// the arrows and page keys, digits, or Shift with a letter (which types a capital).
    Unusable,
    /// Alt (and AltGr) is not used.
    Alt,
    /// A key a tool uses (V, P, S, U, D), Help (F1), or a fixed chord.
    Reserved,
    /// Another command already has it: that command's label.
    Taken(String),
    /// A plain letter of the extra keyboard shortcuts, which are on.
    ExtraKey,
    /// There is no such command.
    UnknownCommand,
}

impl Chord {
    /// A plain key (no modifier, not a function key): read only while nothing has the keyboard.
    pub fn is_plain(&self) -> bool {
        !self.command && !self.shift && !is_function_key(self.key)
    }

    /// The registry's form of it, which the shortcut loop reads.
    pub fn shortcut(&self) -> Shortcut {
        Shortcut { command: self.command, shift: self.shift, mac_ctrl: false, key: self.key.name() }
    }

    /// How it is shown: `Ctrl+Shift+K`, or `⇧⌘K` on macOS.
    pub fn label(&self, mac: bool) -> String {
        self.shortcut().label(mac)
    }

    fn to_json(self) -> Value {
        json!({ "key": self.key.name(), "command": self.command, "shift": self.shift })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let key = egui::Key::from_name(value.get("key")?.as_str()?)?;
        let flag = |name: &str| value.get(name).and_then(Value::as_bool).unwrap_or(false);
        Some(Self { key, command: flag("command"), shift: flag("shift") })
    }
}

fn is_function_key(key: egui::Key) -> bool {
    use egui::Key::*;
    matches!(key, F1 | F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12)
}

/// Keys that mean something else when typed: no command may start from them alone.
fn is_editing_or_movement_key(key: egui::Key) -> bool {
    use egui::Key::*;
    matches!(
        key,
        Escape
            | Tab
            | Enter
            | Backspace
            | Delete
            | Insert
            | Space
            | ArrowLeft
            | ArrowRight
            | ArrowUp
            | ArrowDown
            | Home
            | End
            | PageUp
            | PageDown
            | Num0
            | Num1
            | Num2
            | Num3
            | Num4
            | Num5
            | Num6
            | Num7
            | Num8
            | Num9
    )
}

fn is_letter(key: egui::Key) -> bool {
    key.name().len() == 1 && key.name().chars().all(|c| c.is_ascii_alphabetic())
}

/// The keys the user has given to commands: command id to chord.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandKeys {
    map: BTreeMap<&'static str, Chord>,
}

impl CommandKeys {
    /// The chord `id` was given, if any.
    pub fn get(&self, id: &str) -> Option<Chord> {
        self.map.get(id).copied()
    }

    /// Every given chord, by command id.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, Chord)> + '_ {
        self.map.iter().map(|(id, chord)| (*id, *chord))
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Take away the chord `id` was given.
    pub fn clear(&mut self, id: &str) {
        self.map.remove(id);
    }

    pub fn clear_all(&mut self) {
        self.map.clear();
    }

    /// Give `id` the chord `chord`, in place of the one it had. `extra` is the extra keyboard
    /// shortcuts when they are on: their letters are then not free.
    pub fn set(&mut self, id: &str, chord: Chord, extra: Option<&Bindings>) -> Result<(), ChordError> {
        let spec = command(id).ok_or(ChordError::UnknownCommand)?;
        self.check(id, chord, extra)?;
        self.map.insert(spec.id, chord);
        Ok(())
    }

    /// Whether `chord` may be given to `id`.
    pub fn check(&self, id: &str, chord: Chord, extra: Option<&Bindings>) -> Result<(), ChordError> {
        if is_editing_or_movement_key(chord.key) && !chord.command {
            return Err(ChordError::Unusable);
        }
        if chord.is_plain() || (chord.shift && !chord.command && !is_function_key(chord.key)) {
            // A letter or symbol typed alone: Shift with it types another character.
            if chord.shift {
                return Err(ChordError::Unusable);
            }
            if TOOL_KEYS.contains(&chord.key) {
                return Err(ChordError::Reserved);
            }
            if let Some(bindings) = extra
                && is_letter(chord.key)
                && let Some(c) = chord.key.name().chars().next()
                && (bindings.kind_of(c.to_ascii_lowercase()).is_some() || bindings.kind_of(c.to_ascii_uppercase()).is_some())
            {
                return Err(ChordError::ExtraKey);
            }
        }
        if chord.key == egui::Key::F1 && !chord.command && !chord.shift {
            return Err(ChordError::Reserved);
        }
        if chord.command && !chord.shift && FIXED_CHORDS.contains(&chord.key) {
            return Err(ChordError::Reserved);
        }
        if chord.command && chord.shift && matches!(chord.key, egui::Key::G | egui::Key::Plus | egui::Key::Equals | egui::Key::Minus) {
            return Err(ChordError::Reserved);
        }
        // The keys the registry gives commands (the same chord with Ctrl held on any platform).
        let wanted = chord.shortcut();
        if let Some(spec) = COMMANDS.iter().find(|spec| {
            spec.shortcut.is_some_and(|s| {
                !s.mac_ctrl && s.command == wanted.command && s.shift == wanted.shift && egui::Key::from_name(s.key) == Some(chord.key)
            })
        }) {
            return Err(ChordError::Taken(spec.label.to_owned()));
        }
        if let Some((other, _)) = self.map.iter().find(|(other, c)| **other != id && **c == chord) {
            let label = command(other).map_or(*other, |spec| spec.label);
            return Err(ChordError::Taken(label.to_owned()));
        }
        Ok(())
    }

    /// For the settings file.
    pub fn to_json(&self) -> Value {
        Value::Object(self.map.iter().map(|(id, chord)| ((*id).to_owned(), chord.to_json())).collect())
    }

    /// From saved settings, which are untrusted: unknown commands, unreadable keys and clashes are
    /// skipped one by one, and the rest are kept. The extra keyboard shortcuts are not looked at
    /// (they are another setting); turning them on later is checked when a key is chosen.
    pub fn from_json(value: &Value) -> Self {
        let mut keys = Self::default();
        let Some(map) = value.as_object() else { return keys };
        for (id, chord) in map.iter().take(MAX_SAVED) {
            if let Some(chord) = Chord::from_json(chord) {
                let _ = keys.set(id, chord, None);
            }
        }
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(key: egui::Key, command: bool, shift: bool) -> Chord {
        Chord { key, command, shift }
    }

    #[test]
    fn a_free_key_is_given_to_a_command_and_read_back() {
        let mut keys = CommandKeys::default();
        assert!(keys.set("page.rotate", chord(egui::Key::J, true, true), None).is_ok());
        assert_eq!(keys.get("page.rotate"), Some(chord(egui::Key::J, true, true)));
        assert_eq!(keys.iter().count(), 1);
        keys.clear("page.rotate");
        assert!(keys.is_empty());
    }

    #[test]
    fn a_key_another_command_has_is_refused_and_says_which() {
        let mut keys = CommandKeys::default();
        // Ctrl+O is Open in the registry.
        match keys.set("page.rotate", chord(egui::Key::O, true, false), None) {
            Err(ChordError::Taken(label)) => assert!(label.contains("Open"), "{label}"),
            other => panic!("expected Taken, got {other:?}"),
        }
        assert!(keys.set("page.rotate", chord(egui::Key::J, true, true), None).is_ok());
        assert_eq!(keys.set("page.rotate_ccw", chord(egui::Key::J, true, true), None).map_err(|e| matches!(e, ChordError::Taken(_))), Err(true));
        assert!(keys.set("page.rotate", chord(egui::Key::J, true, true), None).is_ok(), "a command may keep its own key");
    }

    #[test]
    fn tool_keys_fixed_chords_and_help_cannot_be_taken() {
        let keys = CommandKeys::default();
        for key in [egui::Key::V, egui::Key::P, egui::Key::S, egui::Key::U, egui::Key::D] {
            assert_eq!(keys.check("page.rotate", chord(key, false, false), None), Err(ChordError::Reserved), "{key:?}");
        }
        for key in [egui::Key::C, egui::Key::V, egui::Key::A, egui::Key::F, egui::Key::Num0] {
            assert_eq!(keys.check("page.rotate", chord(key, true, false), None), Err(ChordError::Reserved), "{key:?}");
        }
        assert_eq!(keys.check("page.rotate", chord(egui::Key::F1, false, false), None), Err(ChordError::Reserved));
    }

    #[test]
    fn keys_that_type_or_move_are_not_usable_alone() {
        let keys = CommandKeys::default();
        for key in [egui::Key::Escape, egui::Key::Tab, egui::Key::Enter, egui::Key::Space, egui::Key::ArrowLeft, egui::Key::Num5, egui::Key::PageDown]
        {
            assert_eq!(keys.check("page.rotate", chord(key, false, false), None), Err(ChordError::Unusable), "{key:?}");
        }
        assert_eq!(keys.check("page.rotate", chord(egui::Key::J, false, true), None), Err(ChordError::Unusable), "Shift+J types a capital");
        assert!(keys.check("page.rotate", chord(egui::Key::ArrowLeft, true, true), None).is_ok(), "with Ctrl they are keys of their own");
    }

    #[test]
    fn a_plain_letter_is_plain_and_a_function_key_is_not() {
        assert!(chord(egui::Key::J, false, false).is_plain());
        assert!(!chord(egui::Key::J, true, false).is_plain());
        assert!(!chord(egui::Key::F5, false, false).is_plain());
    }

    #[test]
    fn a_letter_of_the_extra_keyboard_shortcuts_is_taken_only_while_they_are_on() {
        let keys = CommandKeys::default();
        let bindings = Bindings::default();
        // `h` scrolls left by default in the extra shortcuts.
        assert_eq!(keys.check("page.rotate", chord(egui::Key::H, false, false), Some(&bindings)), Err(ChordError::ExtraKey));
        assert!(keys.check("page.rotate", chord(egui::Key::H, false, false), None).is_ok());
    }

    #[test]
    fn saved_keys_survive_a_round_trip_and_junk_is_skipped() {
        let mut keys = CommandKeys::default();
        keys.set("page.rotate", chord(egui::Key::J, true, true), None).unwrap();
        keys.set("page.rotate_ccw", chord(egui::Key::K, false, false), None).unwrap();
        assert_eq!(CommandKeys::from_json(&keys.to_json()), keys);
        let junk = json!({
            "no.such.command": { "key": "J", "command": true },
            "page.rotate": { "key": "NotAKey", "command": true },
            "page.rotate_ccw": "Ctrl+K",
            "file.open": { "key": "O", "command": true },
            "edit.undo": { "key": "J", "command": true, "shift": true },
        });
        let read = CommandKeys::from_json(&junk);
        assert_eq!(read.iter().count(), 1, "only the usable one is kept");
        assert_eq!(read.get("edit.undo"), Some(chord(egui::Key::J, true, true)));
        assert!(CommandKeys::from_json(&json!(5)).is_empty());
    }

    #[test]
    fn the_registry_form_of_a_chord_reads_back_as_the_same_key() {
        let c = chord(egui::Key::J, true, true);
        let s = c.shortcut();
        assert_eq!((s.command, s.shift, s.mac_ctrl, egui::Key::from_name(s.key)), (true, true, false, Some(egui::Key::J)));
        assert_eq!(c.label(false), "Ctrl+Shift+J");
    }
}
