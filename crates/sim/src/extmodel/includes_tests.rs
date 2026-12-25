// SPDX-License-Identifier: GPL-3.0-or-later
//! Following includes inside model files, and spotting user includes that leave
//! the project folder.

use super::*;
use std::collections::BTreeMap;

/// Files by `dir/path`, as a zip or a folder would hold them.
struct Folder(BTreeMap<String, String>);

impl IncludeResolver for Folder {
    fn resolve(&mut self, dir: &str, path: &str) -> Found {
        if path == "outside.lib" {
            return Found::NeedsApproval {
                real_path: "/elsewhere/outside.lib".into(),
            };
        }
        let key = clean_path(&format!("{dir}/{path}"));
        match self.0.get(&key) {
            Some(text) => Found::File {
                dir: key.rsplit_once('/').map_or("", |(d, _)| d).to_owned(),
                shown: key.clone(),
                key,
                text: text.clone(),
            },
            None => Found::Missing,
        }
    }
}

#[test]
fn includes_are_inlined_checked_and_reported() {
    let folder = Folder(BTreeMap::from([
        (
            "m/common.lib".to_owned(),
            ".include sub/deep.lib\n.model DCOM D(IS=1n)\n".to_owned(),
        ),
        ("m/sub/deep.lib".to_owned(), ".model DDEEP D(IS=2n)".to_owned()),
        (
            "m/sections.lib".to_owned(),
            ".lib fast\n.model DF D(IS=3n)\n.endl fast\n.lib slow\n.model DS D(IS=4n)\n.endl slow\n"
                .to_owned(),
        ),
        ("m/loop.lib".to_owned(), ".include loop.lib\n".to_owned()),
        (
            "m/evil.lib".to_owned(),
            ".control\nshell rm -rf x\n.endc\n".to_owned(),
        ),
    ]));
    let top = ".include common.lib\n.lib 'sections.lib' slow\n.include missing.lib\n\
               .include outside.lib\n.include loop.lib\n.include evil.lib\n\
               .include http://x/y.lib\n.subckt U1 a b\nD1 a b DDEEP\n.ends\n";
    let mut resolver = folder;
    let (text, report) =
        inline_includes(top, "top.lib", "m", &mut resolver, IncludeLimits::default());
    assert!(text.contains(".model DCOM") && text.contains(".model DDEEP"));
    assert!(text.contains("\n.model DS") && !text.contains("\n.model DF"));
    assert!(!text.contains(".control"));
    // Unfound lines stay, so the import can ask for them.
    assert!(text.contains(".include missing.lib") && text.contains(".include outside.lib"));
    let states: Vec<(&str, IncludeState)> =
        report.iter().map(|s| (s.path.as_str(), s.state)).collect();
    assert_eq!(
        states,
        vec![
            ("common.lib", IncludeState::Included),
            ("sub/deep.lib", IncludeState::Included),
            ("sections.lib", IncludeState::Included),
            ("missing.lib", IncludeState::Missing),
            ("outside.lib", IncludeState::NeedsApproval),
            ("loop.lib", IncludeState::Included),
            ("loop.lib", IncludeState::Refused),
            ("evil.lib", IncludeState::Refused),
            ("http://x/y.lib", IncludeState::Refused),
        ]
    );
    // The last line of `deep.lib` has no end.
    let whole = |line: &str| line == ".model DDEEP D(IS=2n)";
    assert!(text.lines().any(whole), "{text}");
}

#[test]
fn user_includes_outside_the_project_are_listed() {
    let deck = "* t\n.include models/local.lib\n.include ../shared/opamp.lib\n\
                .lib /opt/models/board.lib tt\n.lib $PDK_ROOT/sky130A/models.lib tt\n\
                .include /home/me/proj/abs_inside.lib\n.lib section\n.include ~/models/x.lib\n";
    assert_eq!(
        includes_outside_folder(deck, "/home/me/proj"),
        vec![
            (3, "../shared/opamp.lib".to_owned()),
            (4, "/opt/models/board.lib".to_owned()),
            (8, "~/models/x.lib".to_owned()),
        ]
    );
    assert_eq!(
        includes_outside_folder(
            ".include ..\\lib\\a.lib\n.include sub\\b.lib\n",
            "C:\\Work\\Proj"
        ),
        vec![(1, "..\\lib\\a.lib".to_owned())]
    );
}
