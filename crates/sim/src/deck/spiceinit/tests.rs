// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn sanitizes_real_sky130_and_ihp_spiceinit_directives() -> Result<(), SimError> {
    let sky130_spinit = "\
* .spiceinit for use with Skywater PDK and ngspice KLU
set ngbehavior=hsa     ; set compatibility for reading PDK libs
set skywaterpdk        ; skip some checks for faster lib loading
set ng_nomodcheck      ; don't check the model parameters
set num_threads=8      ; CPU processor cores available
option noinit          ; don't print operating point data
option klu             ; select KLU as matrix solver
";
    let sky = sanitize_spiceinit(sky130_spinit, None, &BTreeMap::new())?;
    assert!(sky.text.contains("set ngbehavior=hsa\n"));
    assert!(sky.text.contains("set skywaterpdk\n"));
    assert!(sky.text.contains("option klu\n"));
    assert_eq!(sky.text, sky.wasm_text);
    assert!(sky.osdi_libs.is_empty());

    let mut vars = BTreeMap::new();
    vars.insert("PDK_ROOT".to_owned(), "/pdks".to_owned());
    vars.insert("PDK".to_owned(), "ihp-sg13g2".to_owned());
    let ihp_init = "\
setcs sourcepath = ( $sourcepath $PDK_ROOT/$PDK/libs.tech/ngspice/models )
osdi '$PDK_ROOT/$PDK/libs.tech/ngspice/osdi/psp103.osdi'
osdi 'rel/r3_cmc.osdi'
";
    let ihp = sanitize_spiceinit(ihp_init, Some("/pdks/ihp-sg13g2/libs.tech/ngspice"), &vars)?;
    assert!(
        ihp.text.contains(
            "setcs sourcepath = ( $sourcepath /pdks/ihp-sg13g2/libs.tech/ngspice/models )"
        )
    );
    assert!(
        ihp.text
            .contains("osdi /pdks/ihp-sg13g2/libs.tech/ngspice/osdi/psp103.osdi")
    );
    assert!(
        ihp.text
            .contains("osdi /pdks/ihp-sg13g2/libs.tech/ngspice/rel/r3_cmc.osdi")
    );
    assert!(!ihp.wasm_text.contains("osdi"));
    assert_eq!(ihp.osdi_libs.len(), 2);
    assert_eq!(ihp.diagnostics.len(), 2);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn an_empty_start_up_file_does_not_hide_the_next_one() -> std::io::Result<()> {
    let root = std::env::temp_dir().join(format!("lunarschem-init-{}", std::process::id()));
    let dirs = ["a", "b"].map(|d| root.join(d));
    for (dir, text) in dirs.iter().zip(["", "set ngbehavior=hsa\n"]) {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(".spiceinit"), text)?;
    }
    let names = dirs.each_ref().map(|d| d.display().to_string());
    let found = discover_pdk_spiceinit_checked(&names, None);
    std::fs::remove_dir_all(&root)?;
    assert!(matches!(found, Ok(Some((_, dir))) if dir.ends_with("b")));
    Ok(())
}

/// A GF180 run took the start-up file of the IHP PDK installed beside it, whose compiled models
/// it has not got.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_deck_uses_the_start_up_file_of_the_pdk_it_reads() -> std::io::Result<()> {
    let root = std::env::temp_dir().join(format!("lunarschem-deck-pdk-{}", std::process::id()));
    let dirs = ["gf", "ihp"].map(|d| root.join(d).join("libs.tech/ngspice"));
    for dir in &dirs {
        std::fs::create_dir_all(dir.join("models"))?;
    }
    std::fs::write(dirs[1].join("models/mos.lib"), "* mos\n")?;
    let names = dirs.each_ref().map(|d| d.display().to_string());
    let used = |deck: &str, active| crate::model_dirs_of_deck(deck, &names, active);
    let absolute = used(&format!(".lib {}/sm.lib tt\n", names[0]), Some("ihp"));
    let relative = used(".lib mos.lib tt\n", Some("gf"));
    let unknown = used(".include mine.lib\n", Some("gf"));
    let plain = used("R1 a 0 1k\n.op\n", Some("ihp"));
    std::fs::remove_dir_all(&root)?;
    assert_eq!(absolute, [names[0].clone()]);
    assert_eq!(relative, [names[1].clone()]);
    assert_eq!(unknown, [names[0].clone()]);
    assert_eq!(plain, Vec::<String>::new());
    Ok(())
}

#[test]
fn rejects_shell_escapes_unknown_commands_and_non_osdi_loads() {
    let vars = BTreeMap::new();
    assert!(matches!(
        sanitize_spiceinit("shell rm -rf /\n", None, &vars),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        sanitize_spiceinit("!whoami\n", None, &vars),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        sanitize_spiceinit("set evil_var=1\n", None, &vars),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        sanitize_spiceinit("osdi /tmp/not_a_lib.so\n", None, &vars),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        sanitize_spiceinit("set ngbehavior=`id`\n", None, &vars),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        sanitize_spiceinit("osdi \"evil.so\" \"fake.osdi\"\n", None, &vars),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        sanitize_spiceinit("osdi ../evil.osdi\n", Some("/pdks/safe"), &vars),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        sanitize_spiceinit("set ngbehavior=hsa evil=1\n", None, &vars),
        Err(SimError::UnsafeDeck(_))
    ));
    assert!(matches!(
        sanitize_spiceinit("set ngbehavior=hsa > /tmp/pwn\n", None, &vars),
        Err(SimError::UnsafeDeck(_))
    ));

    let pre = sanitize_spiceinit("pre_osdi /pdks/a.osdi\n", None, &vars);
    assert!(pre.as_ref().is_ok_and(|s| s.text == "osdi /pdks/a.osdi\n"));

    #[cfg(not(target_arch = "wasm32"))]
    {
        assert!(matches!(
            discover_pdk_spiceinit_checked(&[], Some("/definitely/missing/spiceinit_xyz")),
            Err(SimError::InvalidConfig(_))
        ));
    }
}
