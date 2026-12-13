// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for `netgen` that use its private items.

use super::*;

#[test]
fn only_known_good_words_are_a_match() {
    let verdict = |tail: &str| parse_summary(&format!("...\nFinal result: {tail}\n")).verdict;
    for good in [
        "Circuits match uniquely.\n.",
        "\nCircuits match with 2 symmetries.\nPort matching may fail to disambiguate symmetries.",
    ] {
        assert_eq!(verdict(good), Verdict::Match, "{good}");
    }
    for bad in [
        "Circuits match uniquely.\nProperty errors were found.",
        "Circuits match uniquely with port errors.",
        "Circuits match uniquely.\n\nThe following subcells failed to match:\n inv(1)",
        "Netlists do not match.",
        "Top level cell failed pin matching.",
    ] {
        assert_eq!(verdict(bad), Verdict::Mismatch, "{bad}");
    }
    assert_eq!(verdict(""), Verdict::Unknown);
    assert_eq!(
        verdict("Circuits match uniquely.\nSomething new."),
        Verdict::Unknown
    );
    assert_eq!(parse_summary("no result").verdict, Verdict::Unknown);
}

/// Cut from real reports: a changed width, a deleted transistor, a renamed pin.
#[test]
fn differences_name_both_sides() -> Result<(), String> {
    let width = r#"[{"pins":[["1"],["1"]]},{"name":["inv","inv"],"devices":[[["p",1],["n",1]],[["p",1],["n",1]]],
            "nets":[6,6],"badnets":[],"badelements":[],
            "properties":[[["n:1",[["w","0.65"]]],["n:M1",[["w","0.7"]]]]],"pins":[["A"],["A"]]}]"#;
    let d = parse_details(width)?;
    assert_eq!((d.devices, d.nets, d.total), ((2, 2), (6, 6), 1));
    let first = d.differences.first().ok_or("none")?;
    assert_eq!(first.schematic.as_deref(), Some("n:M1"));
    assert_eq!(first.detail, "w: layout 0.65, schematic 0.7");

    let deleted = r#"[{"name":["inv","inv"],"badnets":[[[["Y",[["p","1|3",1]]]],[["(no matching net)",[["","",0]]]]]],
            "badelements":[[[["p:0",[["1",2]]]],[["(no matching instance)",[["",0]]]]]],
            "pins":[["Y"],["(no matching pin)"]]}]"#;
    let d = parse_details(deleted)?;
    let kinds: Vec<_> = d
        .differences
        .iter()
        .map(|d| (d.kind, &d.schematic))
        .collect();
    assert_eq!(
        kinds,
        [
            (DifferenceKind::Net, &None),
            (DifferenceKind::Device, &None)
        ]
    );

    let pin =
        r#"[{"name":["inv","inv"],"badnets":[],"pins":[["Y","a"],["(no matching pin)","A"]]}]"#;
    let d = parse_details(pin)?;
    assert_eq!(d.differences.len(), 1);
    assert!(parse_details("{").is_err());
    Ok(())
}
