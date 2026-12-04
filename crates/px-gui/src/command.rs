//! Named commands, their default shortcuts and the user keymap from `settings.toml`.
//!
//! A `Command` has a stable id for `[keymap]`, a title for the Keyboard page and default shortcuts. The resolved
//! keymap is built when the settings change, never per frame.

use egui::{Context, Key, Modifiers};
use px_app::t;
use std::collections::BTreeMap;
use std::sync::RwLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Open,
    Prev,
    Next,
    First,
    Last,
    RotateCw,
    RotateCcw,
    SaveRotation,
    Resize,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    ZoomActual,
    Fullscreen,
    ToggleFilmstrip,
    Settings,
    About,
    Exit,
}

pub struct Def {
    pub command: Command,
    /// Name in `[keymap]`.
    pub id: &'static str,
    /// Catalog key of the title.
    pub title: &'static str,
    pub defaults: &'static [&'static str],
}

const fn def(
    command: Command,
    id: &'static str,
    title: &'static str,
    defaults: &'static [&'static str],
) -> Def {
    Def {
        command,
        id,
        title,
        defaults,
    }
}

pub const COMMANDS: &[Def] = &[
    def(Command::Open, "open", "cmd.open", &["ctrl+o"]),
    def(Command::Prev, "prev", "cmd.prev", &["left", "pageup"]),
    def(
        Command::Next,
        "next",
        "cmd.next",
        &["right", "pagedown", "space"],
    ),
    def(Command::First, "first", "cmd.first", &["home"]),
    def(Command::Last, "last", "cmd.last", &["end"]),
    def(Command::RotateCw, "rotate_cw", "cmd.rotate_cw", &["r"]),
    def(
        Command::RotateCcw,
        "rotate_ccw",
        "cmd.rotate_ccw",
        &["shift+r", "l"],
    ),
    def(
        Command::SaveRotation,
        "save_rotation",
        "cmd.save_rotation",
        &["ctrl+s"],
    ),
    def(Command::Resize, "resize", "cmd.resize", &["ctrl+r"]),
    def(
        Command::ZoomIn,
        "zoom_in",
        "cmd.zoom_in",
        &["plus", "equals", "shift+equals"],
    ),
    def(Command::ZoomOut, "zoom_out", "cmd.zoom_out", &["minus"]),
    def(Command::ZoomFit, "zoom_fit", "cmd.zoom_fit", &["0"]),
    def(
        Command::ZoomActual,
        "zoom_actual",
        "cmd.zoom_actual",
        &["1"],
    ),
    def(
        Command::Fullscreen,
        "fullscreen",
        "cmd.fullscreen",
        &["f11", "enter"],
    ),
    def(
        Command::ToggleFilmstrip,
        "toggle_filmstrip",
        "cmd.toggle_filmstrip",
        &["f"],
    ),
    def(
        Command::Settings,
        "settings",
        "cmd.settings",
        &["ctrl+comma"],
    ),
    def(Command::About, "about", "cmd.about", &["f1"]),
    def(Command::Exit, "exit", "cmd.exit", &["ctrl+q"]),
];

impl Command {
    pub fn def(self) -> &'static Def {
        COMMANDS
            .iter()
            .find(|d| d.command == self)
            .expect("every command has a definition")
    }
}

/// A key with its modifiers, e.g. Ctrl+Shift+N.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub modifiers: Modifiers,
    pub key: Key,
}

impl Shortcut {
    /// Parses `ctrl+shift+n`: case-insensitive, `+`-separated, modifiers `ctrl`, `cmd` (macOS), `shift`, `alt`,
    /// key last.
    pub fn parse(text: &str) -> Option<Self> {
        let mut modifiers = Modifiers::NONE;
        let mut key = None;
        for part in text.split('+') {
            let part = part.trim().to_ascii_lowercase();
            match part.as_str() {
                "ctrl" => modifiers.ctrl = true,
                "cmd" => modifiers.mac_cmd = true,
                "shift" => modifiers.shift = true,
                "alt" => modifiers.alt = true,
                _ if key.is_none() => key = Some(key_from_name(&part)?),
                _ => return None,
            }
        }
        Some(Self {
            modifiers,
            key: key?,
        })
    }

    /// The canonical stored form, e.g. `ctrl+shift+n`.
    pub fn id(&self) -> String {
        self.text(|s| s.to_ascii_lowercase())
    }

    /// The form shown to the user, e.g. `Ctrl+Shift+N`.
    pub fn display(&self) -> String {
        self.text(str::to_owned)
    }

    fn text(&self, case: impl Fn(&str) -> String) -> String {
        let mut out = String::new();
        for (on, name) in [
            (self.modifiers.ctrl, "Ctrl"),
            (self.modifiers.mac_cmd, "Cmd"),
            (self.modifiers.shift, "Shift"),
            (self.modifiers.alt, "Alt"),
        ] {
            if on {
                out.push_str(&case(name));
                out.push('+');
            }
        }
        out + &case(&key_name(self.key))
    }

    fn weight(&self) -> u32 {
        u32::from(self.modifiers.ctrl)
            + u32::from(self.modifiers.mac_cmd)
            + u32::from(self.modifiers.shift)
            + u32::from(self.modifiers.alt)
    }

    /// Whether Ctrl, Cmd or Alt is part of the shortcut: such shortcuts also work while a text field has focus.
    fn is_chord(&self) -> bool {
        self.modifiers.ctrl || self.modifiers.mac_cmd || self.modifiers.alt
    }
}

fn key_name(key: Key) -> String {
    match key {
        Key::Comma => "Comma".to_owned(),
        Key::Plus => "Plus".to_owned(),
        other => other.name().to_owned(),
    }
}

fn key_from_name(name: &str) -> Option<Key> {
    Key::ALL
        .iter()
        .copied()
        .find(|k| key_name(*k).eq_ignore_ascii_case(name))
        .or_else(|| Key::from_name(name))
}

/// A default shortcut as written for Windows and Linux, in the form of this platform: macOS uses Cmd where they
/// use Ctrl.
fn platform_default(shortcut: &str, mac: bool) -> String {
    if mac {
        shortcut.replace("ctrl+", "cmd+")
    } else {
        shortcut.to_owned()
    }
}

impl Def {
    pub fn default_shortcuts(&self) -> Vec<String> {
        self.defaults
            .iter()
            .map(|s| platform_default(s, cfg!(target_os = "macos")))
            .collect()
    }
}

pub struct Binding {
    pub shortcut: Shortcut,
    pub command: Command,
}

#[derive(Default)]
pub struct Keymap {
    /// Most specific modifiers first, so Shift+R is tried before R.
    pub bindings: Vec<Binding>,
}

/// Shortcut strings of `command`: the override when present, else the defaults.
fn strings(command: Command, overrides: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let d = command.def();
    overrides
        .get(d.id)
        .cloned()
        .unwrap_or_else(|| d.default_shortcuts())
}

/// Defaults plus `overrides`. Unknown ids and unparsable shortcuts are skipped and returned as problems.
pub fn resolve(overrides: &BTreeMap<String, Vec<String>>) -> (Keymap, Vec<String>) {
    let mut problems = Vec::new();
    for (id, keys) in overrides {
        if !COMMANDS.iter().any(|d| d.id == id) {
            problems.push(id.clone());
            continue;
        }
        for k in keys.iter().filter(|k| Shortcut::parse(k).is_none()) {
            problems.push(format!("{id} = {k}"));
        }
    }
    let mut bindings: Vec<Binding> = COMMANDS
        .iter()
        .flat_map(|d| {
            shortcuts(d.command, overrides)
                .into_iter()
                .map(|shortcut| Binding {
                    shortcut,
                    command: d.command,
                })
        })
        .collect();
    bindings.sort_by_key(|b| std::cmp::Reverse(b.shortcut.weight()));
    (Keymap { bindings }, problems)
}

/// Shortcuts of `command` under `overrides`, parsed.
pub fn shortcuts(command: Command, overrides: &BTreeMap<String, Vec<String>>) -> Vec<Shortcut> {
    strings(command, overrides)
        .iter()
        .filter_map(|s| Shortcut::parse(s))
        .collect()
}

/// Other commands that share a shortcut with `command`.
pub fn conflicts(command: Command, overrides: &BTreeMap<String, Vec<String>>) -> Vec<Command> {
    let mine = shortcuts(command, overrides);
    COMMANDS
        .iter()
        .map(|d| d.command)
        .filter(|c| *c != command)
        .filter(|c| shortcuts(*c, overrides).iter().any(|s| mine.contains(s)))
        .collect()
}

/// The commands whose shortcut was pressed this frame, consuming the key events. While a text field has focus only
/// shortcuts with Ctrl, Cmd or Alt fire.
pub fn pressed(ctx: &Context, keymap: &Keymap) -> Vec<Command> {
    let typing = ctx.egui_wants_keyboard_input();
    ctx.input_mut(|i| {
        keymap
            .bindings
            .iter()
            .filter(|b| !typing || b.shortcut.is_chord())
            .filter(|b| i.consume_key(b.shortcut.modifiers, b.shortcut.key))
            .map(|b| b.command)
            .collect()
    })
}

/// The keymap the views read shortcut hints from; the app installs it when settings change.
static HINTS: RwLock<Vec<(Command, String)>> = RwLock::new(Vec::new());

pub fn install_hints(overrides: &BTreeMap<String, Vec<String>>) {
    let hints = COMMANDS
        .iter()
        .filter_map(|d| {
            shortcuts(d.command, overrides)
                .first()
                .map(|s| (d.command, s.display()))
        })
        .collect();
    *HINTS.write().unwrap_or_else(|e| e.into_inner()) = hints;
}

/// First shortcut of `command` for tooltips; empty when unbound.
fn hint(command: Command) -> String {
    HINTS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(c, _)| *c == command)
        .map(|(_, s)| s.clone())
        .unwrap_or_default()
}

/// A tooltip text with the live shortcut appended, e.g. `Rotate right (R)`.
pub fn tip(command: Command) -> String {
    let text = t(command.def().title);
    let hint = hint(command);
    if hint.is_empty() {
        text.to_owned()
    } else {
        format!("{text} ({hint})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        entries
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.iter().map(|s| (*s).to_owned()).collect()))
            .collect()
    }

    #[test]
    fn macos_defaults_use_cmd() {
        assert_eq!(platform_default("ctrl+s", true), "cmd+s");
        assert_eq!(platform_default("shift+r", true), "shift+r");
        assert_eq!(platform_default("ctrl+s", false), "ctrl+s");
    }

    #[test]
    fn parse_and_format_round_trip() {
        for text in [
            "ctrl+shift+n",
            "f11",
            "ctrl+comma",
            "shift+r",
            "pageup",
            "plus",
            "minus",
            "0",
            "space",
        ] {
            let s = Shortcut::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(s.id(), text);
        }
        assert_eq!(
            Shortcut::parse("Ctrl+Shift+S").unwrap().display(),
            "Ctrl+Shift+S"
        );
        assert!(Shortcut::parse("ctrl+").is_none());
        assert!(Shortcut::parse("nope").is_none());
        assert!(Shortcut::parse("a+b").is_none());
    }

    #[test]
    fn every_default_parses_and_ids_are_unique() {
        for d in COMMANDS {
            for s in d.default_shortcuts() {
                assert!(Shortcut::parse(&s).is_some(), "{} {s}", d.id);
            }
        }
        let mut ids: Vec<&str> = COMMANDS.iter().map(|d| d.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
    }

    #[test]
    fn defaults_have_no_conflicts() {
        let none = BTreeMap::new();
        for d in COMMANDS {
            assert!(conflicts(d.command, &none).is_empty(), "{}", d.id);
        }
    }

    #[test]
    fn defaults_resolve_the_documented_bindings() {
        let (keymap, problems) = resolve(&BTreeMap::new());
        assert!(problems.is_empty());
        for (text, command) in [
            ("left", Command::Prev),
            ("pageup", Command::Prev),
            ("right", Command::Next),
            ("pagedown", Command::Next),
            ("space", Command::Next),
            ("home", Command::First),
            ("end", Command::Last),
            ("r", Command::RotateCw),
            ("shift+r", Command::RotateCcw),
            ("l", Command::RotateCcw),
            ("ctrl+s", Command::SaveRotation),
            ("ctrl+r", Command::Resize),
            ("0", Command::ZoomFit),
            ("1", Command::ZoomActual),
            ("f11", Command::Fullscreen),
            ("enter", Command::Fullscreen),
            ("f", Command::ToggleFilmstrip),
            ("ctrl+o", Command::Open),
            ("ctrl+comma", Command::Settings),
            ("ctrl+q", Command::Exit),
        ] {
            let text = platform_default(text, cfg!(target_os = "macos"));
            let s = Shortcut::parse(&text).unwrap();
            let found = keymap
                .bindings
                .iter()
                .any(|b| b.shortcut == s && b.command == command);
            assert!(found, "{text} -> {command:?}");
        }
    }

    #[test]
    fn overrides_rebind_add_and_unbind() {
        let o = map(&[("resize", &["f3", "ctrl+e"]), ("about", &[])]);
        let (keymap, problems) = resolve(&o);
        assert!(problems.is_empty());
        let keys = |c| {
            shortcuts(c, &o)
                .iter()
                .map(Shortcut::id)
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(Command::Resize), ["f3", "ctrl+e"]);
        assert!(keys(Command::About).is_empty());
        assert!(!keymap.bindings.iter().any(|b| b.command == Command::About));
    }

    #[test]
    fn bad_entries_are_reported_and_skipped() {
        let o = map(&[("nonsense", &["f9"]), ("open", &["ctrl+o", "ctrl+bogus"])]);
        let (keymap, problems) = resolve(&o);
        assert_eq!(problems, ["nonsense", "open = ctrl+bogus"]);
        assert!(keymap.bindings.iter().any(|b| b.command == Command::Open));
    }

    #[test]
    fn specific_modifiers_come_first_and_conflicts_are_found() {
        let (keymap, _) = resolve(&BTreeMap::new());
        let weights: Vec<u32> = keymap
            .bindings
            .iter()
            .map(|b| b.shortcut.weight())
            .collect();
        assert!(weights.windows(2).all(|w| w[0] >= w[1]));
        let o = BTreeMap::from([("first".to_owned(), vec!["end".to_owned()])]);
        assert_eq!(conflicts(Command::First, &o), [Command::Last]);
    }

    #[test]
    fn chords_work_while_typing_and_plain_keys_do_not() {
        let chord = Shortcut::parse("ctrl+s").unwrap();
        let plain = Shortcut::parse("r").unwrap();
        let alt = Shortcut::parse("alt+left").unwrap();
        let shifted = Shortcut::parse("shift+r").unwrap();
        assert!(chord.is_chord() && alt.is_chord());
        assert!(!plain.is_chord() && !shifted.is_chord());
    }
}
