// SPDX-License-Identifier: GPL-3.0-or-later
//! The file ending of a name typed in a Save dialog.
//!
//! The dialogs of Linux give back a name just as it was typed. Without its ending, a file is passed
//! by in the dialogs and lists that look for one, so the ending is added here.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The endings, without the dot, that a file of one kind may have.
#[derive(Debug, Clone, Copy)]
pub(super) struct Endings {
    /// Those that are known. The first is added, unless the suggested name has another one.
    pub(super) known: &'static [&'static str],
    /// Plain text can go by other endings too, such as `.txt`. One with a digit, as in `amp.v2`, is
    /// still taken for a part of the name.
    pub(super) or_other: bool,
}

impl Endings {
    pub(super) const fn only(known: &'static [&'static str]) -> Self {
        Self {
            known,
            or_other: false,
        }
    }

    pub(super) const fn or_other(known: &'static [&'static str]) -> Self {
        Self {
            known,
            or_other: true,
        }
    }

    fn fits(self, ending: &str) -> bool {
        self.known.iter().any(|e| e.eq_ignore_ascii_case(ending))
            || self.or_other
                && !ending.is_empty()
                && ending.chars().all(|c| c.is_ascii_alphabetic())
    }

    /// `path` with the ending of `suggested`, or `None` when it has a fitting one, or is a plain text
    /// that had none before, such as a `Makefile`.
    fn added(self, path: &Path, suggested: &str) -> Option<PathBuf> {
        let ending = |path: &Path| path.extension()?.to_str().map(str::to_owned);
        if ending(path).is_some_and(|e| self.fits(&e)) {
            return None;
        }
        let ending = ending(Path::new(suggested));
        if self.or_other && ending.is_none() {
            return None;
        }
        let ending = ending.filter(|e| self.fits(e));
        let ending = ending.as_deref().or_else(|| self.known.first().copied())?;
        let mut name: OsString = path.file_name()?.to_owned();
        if !name.to_string_lossy().ends_with('.') {
            name.push(".");
        }
        name.push(ending);
        Some(path.with_file_name(name))
    }
}

/// Where to save: what `pick` gives for a suggested name and a folder to start in, with its ending.
/// The dialog asks before it lets another file be replaced, but only about the name as typed. So when
/// the name with the ending is taken, `replace` asks, and a No leads back to the dialog.
pub(super) fn pick_with_ending(
    endings: Endings,
    suggested: &str,
    mut pick: impl FnMut(&str, Option<&Path>) -> Option<PathBuf>,
    replace: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let mut picked = pick(suggested, None)?;
    loop {
        let Some(full) = endings.added(&picked, suggested) else {
            return Some(picked);
        };
        if !full.exists() || replace(&full) {
            return Some(full);
        }
        let name = full.file_name()?.to_string_lossy().into_owned();
        picked = pick(&name, full.parent())?;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const SHEET: Endings = Endings::only(&["lsch", "sch"]);
    const TEXT: Endings = Endings::or_other(&["cir", "spice"]);

    #[test]
    fn a_name_without_its_ending_gets_the_one_of_what_is_saved() {
        let added = |endings: Endings, name: &str, suggested: &str| {
            let path = Path::new("/w").join(name);
            let full = endings.added(&path, suggested).unwrap_or(path);
            full.file_name().map(|n| n.to_string_lossy().into_owned())
        };
        for (name, suggested, expected) in [
            ("amp", "Untitled.lsch", "amp.lsch"),
            ("amp", "old.sch", "amp.sch"),
            ("amp", "old", "amp.lsch"),
            ("amp.", "Untitled.lsch", "amp.lsch"),
            ("amp.v2", "Untitled.lsch", "amp.v2.lsch"),
            ("amp.final", "Untitled.lsch", "amp.final.lsch"),
            ("amp.lsch", "old.sch", "amp.lsch"),
            ("AMP.SCH", "Untitled.lsch", "AMP.SCH"),
        ] {
            assert_eq!(added(SHEET, name, suggested).as_deref(), Some(expected));
        }
        for (name, expected) in [
            ("amp", "amp.spice"),
            ("amp.txt", "amp.txt"),
            ("amp.v2", "amp.v2.spice"),
        ] {
            assert_eq!(added(TEXT, name, "x.spice").as_deref(), Some(expected));
        }
        assert_eq!(added(TEXT, "Makefile", "Make").as_deref(), Some("Makefile"));
    }

    #[test]
    fn a_file_with_the_added_ending_is_only_replaced_after_a_question() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("lunarschem-save-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("amp.lsch"), "")?;
        let run = |answers: &[&str], yes: bool| {
            let seen = RefCell::new(Vec::new());
            let asked = RefCell::new(0);
            let mut answers = answers.iter();
            let got = pick_with_ending(
                SHEET,
                "Untitled.lsch",
                |name, folder| {
                    seen.borrow_mut().push((name.to_owned(), folder.is_some()));
                    answers.next().map(|name| dir.join(name))
                },
                |_| {
                    *asked.borrow_mut() += 1;
                    yes
                },
            );
            (got, seen.into_inner(), asked.into_inner())
        };
        assert_eq!(run(&["new"], false).0, Some(dir.join("new.lsch")));
        assert_eq!(run(&["amp"], true).0, Some(dir.join("amp.lsch")));
        // The dialog itself has asked about a whole name.
        let (got, _, asked) = run(&["amp.lsch"], false);
        assert_eq!((got, asked), (Some(dir.join("amp.lsch")), 0));
        // After a No, the dialog comes back with the whole name, and can be cancelled.
        let (got, seen, asked) = run(&["amp"], false);
        assert_eq!((got, asked), (None, 1));
        assert_eq!(seen.get(1), Some(&("amp.lsch".to_owned(), true)));
        assert_eq!(run(&["amp", "amp2"], false).0, Some(dir.join("amp2.lsch")));
        std::fs::remove_dir_all(&dir)
    }
}
