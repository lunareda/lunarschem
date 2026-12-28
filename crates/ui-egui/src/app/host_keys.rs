// SPDX-License-Identifier: GPL-3.0-or-later
//! Which shortcuts reach the app, and what they are called there.
//!
//! In a browser the page hears of a key before the browser acts on it, and can keep it for itself
//! ([`app_takes_key`]). Some the browser never gives away, such as closing its tab: those are shown by
//! the way that works there, or not at all ([`shown`]).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use egui::{Key, Modifiers};

/// Where the app gets its keys from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum KeyHost {
    /// Its own window: every key is its own.
    #[default]
    Desktop,
    Browser,
    /// A browser on a Mac, iPad or iPhone, whose own shortcuts all use Cmd: Ctrl is free there.
    AppleBrowser,
}

/// The same for the whole program, so that the text of a tooltip needs no state.
static HOST: AtomicU8 = AtomicU8::new(KeyHost::Desktop as u8);

/// Say where the app runs. Called once, before the first frame.
pub fn set_key_host(host: KeyHost) {
    HOST.store(host as u8, Ordering::Relaxed);
}

pub(crate) fn key_host() -> KeyHost {
    match HOST.load(Ordering::Relaxed) {
        1 => KeyHost::Browser,
        2 => KeyHost::AppleBrowser,
        _ => KeyHost::Desktop,
    }
}

/// The app's shortcuts with Ctrl or Cmd, and whether Shift with them is one too.
const TAKEN: &[(Key, bool)] = &[
    (Key::A, false),
    (Key::D, false),
    (Key::F, true),
    (Key::H, true),
    (Key::K, false),
    (Key::N, false),
    (Key::O, false),
    (Key::P, true),
    (Key::R, false),
    (Key::S, true),
    (Key::W, false),
    (Key::Y, false),
    (Key::Z, true),
    (Key::Num0, false),
    (Key::Comma, false),
    (Key::Enter, false),
    (Key::Slash, false),
    (Key::Space, false),
    (Key::Backtick, false),
];

/// Which presses of Esc the app keeps from a browser. In a full screen window the browser leaves full
/// screen on Esc, so it gets the key only when nothing is left to end in the app.
///
/// The page asks while it handles the press, between two frames: the app says after each one what the
/// next press will find.
pub struct EscapeKey {
    has_work: AtomicBool,
    kept: AtomicBool,
}

impl EscapeKey {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            has_work: AtomicBool::new(false),
            kept: AtomicBool::new(false),
        }
    }

    /// Say whether Esc would end something now. Called after every frame.
    pub fn set_work(&self, has_work: bool) {
        self.has_work.store(has_work, Ordering::Relaxed);
    }

    /// Whether the app keeps this press. While the key stays down the browser sends it again and again
    /// (`repeat`): those go where the first one went, also after that one ended the last thing.
    pub fn take(&self, repeat: bool) -> bool {
        if !repeat {
            let has_work = self.has_work.load(Ordering::Relaxed);
            self.kept.store(has_work, Ordering::Relaxed);
        }
        self.kept.load(Ordering::Relaxed)
    }
}

impl Default for EscapeKey {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether the browser must leave the key called `name` alone, because the app does something with it.
/// For Esc see [`EscapeKey`].
///
/// Not among them: copy, cut and paste, whose text only the browser hands over; and zooming the page,
/// reloading it with F5 and the developer tools, which stay the browser's.
#[must_use]
pub fn app_takes_key(name: &str, modifiers: Modifiers) -> bool {
    let Some(key) = Key::from_name(name) else {
        return false;
    };
    if modifiers.alt {
        return false;
    }
    if modifiers.ctrl || modifiers.mac_cmd {
        TAKEN
            .iter()
            .any(|&(taken, shift)| taken == key && (shift || !modifiers.shift))
    } else {
        // The toolbar menus, and the keys of a plot.
        matches!(key, Key::F10 | Key::F1)
    }
}

/// `keys`, written as in the menus (`Cmd+N`, `Shift+Cmd+F`, `Ctrl/Cmd+R`, `F5`), as the user of this
/// host presses them. Empty where the browser keeps them.
#[must_use]
pub(crate) fn shown(keys: &str) -> String {
    shown_on(key_host(), keys)
}

/// `label [keys]`, or the label alone where the browser keeps the keys.
#[must_use]
pub(crate) fn with_keys(label: &str, keys: &str) -> String {
    let keys = shown(keys);
    if keys.is_empty() {
        label.to_owned()
    } else {
        format!("{label} [{keys}]")
    }
}

/// The name of Ctrl or Cmd, and of Shift with it.
pub(crate) fn command_names(host: KeyHost) -> (&'static str, &'static str) {
    let apple = match host {
        KeyHost::Desktop => cfg!(target_os = "macos"),
        KeyHost::Browser => false,
        KeyHost::AppleBrowser => true,
    };
    if apple {
        ("⌘", "⇧⌘")
    } else {
        ("Ctrl+", "Ctrl+Shift+")
    }
}

fn shown_on(host: KeyHost, keys: &str) -> String {
    let (command, with_shift) = command_names(host);
    if host == KeyHost::Desktop {
        return if keys.contains("Ctrl/Cmd+") {
            keys.to_owned()
        } else {
            keys.replace("Shift+Cmd+", with_shift)
                .replace("Cmd+", command)
        };
    }
    if keys == "F5" {
        return format!("{command}Enter");
    }
    let Some((modifiers, key)) = keys.rsplit_once('+') else {
        return keys.to_owned();
    };
    if !modifiers.contains("Cmd") {
        return keys.to_owned();
    }
    let shift = modifiers.contains("Shift");
    match (host, key, shift) {
        // A new window, closing the tab, and hiding the browser on a Mac.
        (KeyHost::AppleBrowser, "N" | "W" | "H", false) => format!("Ctrl+{key}"),
        (_, "N" | "W", false) => String::new(),
        (_, _, true) => format!("{with_shift}{key}"),
        (_, _, false) => format!("{command}{key}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tools::TOOLS;

    /// Those that the browser keeps, each for a reason in the doc of [`app_takes_key`].
    const LEFT: &[&str] = &["C", "X", "V", "Plus", "Equals", "Minus"];

    fn taken(name: &str, shift: bool) -> bool {
        let shift = if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        let with_ctrl = app_takes_key(name, Modifiers::CTRL | shift);
        let with_cmd = app_takes_key(name, Modifiers::MAC_CMD | shift);
        assert_eq!(with_ctrl, with_cmd, "{name}");
        with_ctrl
    }

    /// A shortcut added to the code and not to the list would still open the browser's own page.
    #[test]
    fn every_shortcut_in_the_code_is_kept_from_the_browser() {
        let sources = [
            include_str!("shortcuts.rs"),
            include_str!("../digital/editor.rs"),
            include_str!("../script/console_ui.rs"),
        ];
        let mut found = 0;
        for source in sources {
            for start in ["command(Key::", "COMMAND, Key::", "CTRL, Key::"] {
                for rest in source.split(start).skip(1) {
                    let name: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
                    let key = TAKEN.iter().any(|(key, _)| format!("{key:?}") == name);
                    assert_ne!(key, LEFT.contains(&name.as_str()), "Ctrl or Cmd+{name}");
                    found += 1;
                }
            }
        }
        assert!(found > 30, "{found} found");
        for tool in TOOLS.iter().filter(|tool| tool.shortcut.contains("Cmd+")) {
            let key = tool.shortcut.rsplit('+').next().unwrap_or_default();
            let shift = tool.shortcut.contains("Shift+");
            assert!(
                LEFT.contains(&key) || taken(key, shift),
                "{}",
                tool.shortcut
            );
        }
    }

    #[test]
    fn the_browser_keeps_what_the_app_does_not_use() {
        for (name, shift) in [("z", false), ("Z", true), ("s", false), (",", false)] {
            assert!(taken(name, shift), "{name}");
        }
        // The clipboard, page zoom, reloading, and the developer tools.
        for (name, shift) in [
            ("c", false),
            ("v", false),
            ("x", false),
            ("+", false),
            ("-", false),
            ("r", true),
            ("i", true),
            ("k", true),
            ("t", false),
        ] {
            assert!(!taken(name, shift), "{name}");
        }
        assert!(!app_takes_key("F5", Modifiers::NONE));
        assert!(!app_takes_key("z", Modifiers::NONE), "typed text");
        // AltGr types a character.
        assert!(!app_takes_key("s", Modifiers::CTRL | Modifiers::ALT));
    }

    #[test]
    fn escape_goes_to_the_browser_once_nothing_is_left_to_end() {
        let key = EscapeKey::new();
        assert!(!key.take(false));
        // A wire is being drawn. The press that ends it is the app's, held down or not.
        key.set_work(true);
        assert!(key.take(false));
        key.set_work(false);
        assert!(key.take(true));
        assert!(key.take(true));
        // The next press leaves full screen, and holding it down does nothing new to the app.
        assert!(!key.take(false));
        key.set_work(true);
        assert!(!key.take(true));
        assert!(!app_takes_key("Escape", Modifiers::NONE));
    }

    #[test]
    fn keys_are_shown_as_they_work_on_each_host() {
        let shown = |keys| [KeyHost::Browser, KeyHost::AppleBrowser].map(|h| shown_on(h, keys));
        assert_eq!(shown("Ctrl/Cmd+Shift+Z"), ["Ctrl+Shift+Z", "⇧⌘Z"]);
        assert_eq!(shown("Shift+Cmd+F"), ["Ctrl+Shift+F", "⇧⌘F"]);
        assert_eq!(shown("Cmd+S"), ["Ctrl+S", "⌘S"]);
        assert_eq!(shown("Cmd+N"), ["", "Ctrl+N"]);
        assert_eq!(shown("Cmd+W"), ["", "Ctrl+W"]);
        assert_eq!(shown("Ctrl/Cmd+H"), ["Ctrl+H", "Ctrl+H"]);
        assert_eq!(shown("F5"), ["Ctrl+Enter", "⌘Enter"]);
        assert_eq!(shown("Shift+K"), ["Shift+K", "Shift+K"]);
        assert_eq!(shown_on(KeyHost::Desktop, "F5"), "F5");
        assert_eq!(shown_on(KeyHost::Desktop, "Ctrl/Cmd+R"), "Ctrl/Cmd+R");
    }
}
