// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::raw::parse_raw_bytes;
use lunarwave::{SignalData, TraceProjection, analyze_bode};

fn ngspice_available() -> bool {
    NativeNgspiceBackend::default().probe_version().is_ok()
}

#[test]
fn live_ngspice_runs_rc_op_ac_and_tran() -> Result<(), Box<dyn std::error::Error>> {
    if !ngspice_available() {
        return Ok(());
    }
    let backend = NativeNgspiceBackend::default();
    let deck = "\
* LunarSchem RC low-pass verification
V1 in 0 DC 1 AC 1 PULSE(0 1 0 1n 1n 5u 10u)
R1 in out 1k
C1 out 0 1n
.op
.ac dec 20 1k 10Meg
.tran 50n 2u
.end
";
    let out = backend.run(&SimRequest::new(deck))?;
    assert_eq!(out.exit_code, 0);
    let ds = parse_raw_bytes(&out.raw_bytes)?;
    assert_eq!(ds.plots.len(), 3);

    // AC plot: theoretical -3dB = 1 / (2*pi*1k*1n) = 159.155 kHz
    let ac = ds
        .plots
        .iter()
        .find(|p| p.plot_name.to_ascii_lowercase().contains("ac"))
        .ok_or("missing AC plot")?;
    let freqs = ac.x_values().ok_or("missing AC frequency axis")?;
    let (_, vout_ac) = ac.signal_by_name("v(out)").ok_or("missing AC v(out)")?;
    let SignalData::Complex(vals) = &vout_ac.data else {
        return Err("expected complex AC samples".into());
    };
    let bode = analyze_bode(&freqs, vals).ok_or("bode analysis returned None")?;
    let f3db = bode.cutoff_3db_hz.ok_or("missing -3dB cutoff")?;
    let rel_err = (f3db - 159_154.94).abs() / 159_154.94;
    assert!(
        rel_err < 0.03,
        "expected ~159.15 kHz -3dB cutoff, got {f3db} Hz (rel_err={rel_err})"
    );
    assert!(
        bode.passband_gain_db.abs() < 0.1,
        "expected ~0 dB passband gain, got {}",
        bode.passband_gain_db
    );

    // OP plot: v(out) == 1.0 V
    let op = ds
        .plots
        .iter()
        .find(|p| p.plot_name.to_ascii_lowercase().contains("operating"))
        .ok_or("missing OP plot")?;
    let (_, vout) = op.signal_by_name("v(out)").ok_or("missing v(out) in OP")?;
    let v_dc = vout.data.real_at(0).ok_or("missing OP sample")?;
    assert!((v_dc - 1.0).abs() < 1e-6);

    // Tran plot sanity check
    let tran = ds
        .plots
        .iter()
        .find(|p| p.plot_name.to_ascii_lowercase().contains("transient"))
        .ok_or("missing Transient plot")?;
    assert!(tran.point_count() > 5);
    assert_eq!(TraceProjection::Real, TraceProjection::Real);
    Ok(())
}

/// The currents of single devices in a layout made results that the Local Bridge could not send.
#[test]
fn currents_inside_a_layout_are_left_out_and_the_others_stay()
-> Result<(), Box<dyn std::error::Error>> {
    if !ngspice_available() {
        return Ok(());
    }
    let deck = "* t\nV1 in 0 DC 1 AC 1\nR1 in out 1k\nX1 out cell\n.subckt cell a\n\
                NAME a inner\n.ends\n.subckt inner a\nR2 a n 1k\nR3 n 0 2k\n.ends\n\
                .option savecurrents\n.op\n.ac dec 5 1 1k\n.end\n";
    let run = |name: &str| -> Result<_, Box<dyn std::error::Error>> {
        let request = SimRequest::new(deck.replace("NAME", name));
        let out = NativeNgspiceBackend::default().run(&request)?;
        Ok(parse_raw_bytes(&out.raw_bytes)?)
    };
    let (all, layout) = (run("Xother")?, run("Xlayout")?);
    assert_eq!((all.plots.len(), layout.plots.len()), (2, 2));
    for (a, b) in all.plots.iter().zip(&layout.plots) {
        assert!(a.signals.iter().any(|s| s.name.contains("r2[i]")));
        assert!(!b.signals.iter().any(|s| s.name.contains("r2[i]")));
        for name in ["v(out)", "i(@r1[i])", "i(v1)"] {
            let (_, before) = a.signal_by_name(name).ok_or("missing before")?;
            let (_, after) = b.signal_by_name(name).ok_or("missing after")?;
            assert_eq!(before.data, after.data, "{name}");
        }
        assert!(b.signal_by_name("v(x1.xlayout.n)").is_some());
    }
    Ok(())
}

#[test]
fn native_backend_rejects_shell_escape_and_outside_sandbox_includes()
-> Result<(), Box<dyn std::error::Error>> {
    let backend = NativeNgspiceBackend::default();
    let bad = "* unsafe\n.control\nshell id\n.endc\n.end\n";
    assert!(matches!(
        backend.run(&SimRequest::new(bad)),
        Err(SimError::UnsafeDeck(_))
    ));

    let sandbox = TempRunDir::create()?;
    let outside = TempRunDir::create()?;
    let outside_lib = outside.path().join("secret.lib");
    fs::write(&outside_lib, "* secret\n")?;
    let deck = format!(
        ".include \"{}\"\nV1 1 0 1\n.op\n.end\n",
        outside_lib.display()
    );
    let err = validate_sandbox_includes(&deck, &[sandbox.path().to_path_buf()], None);
    assert!(matches!(err, Err(SimError::UnsafeDeck(_))));

    let traversal = ".include \"../secret.lib\"\n";
    let err2 = validate_sandbox_includes(traversal, &[sandbox.path().to_path_buf()], None);
    assert!(matches!(err2, Err(SimError::UnsafeDeck(_))));

    // Extra files reject path traversal.
    let stage_dir = TempRunDir::create()?;
    let traversal_extra = vec![("../escape.lib".to_owned(), "* bad\n".to_owned())];
    assert!(matches!(
        stage_extra_files(stage_dir.path(), &traversal_extra),
        Err(SimError::UnsafeDeck(_))
    ));

    // Extra files resolve `.include qa_models.lib` cleanly in native ngspice.
    if backend.probe_version().is_ok() {
        let req = SimRequest {
            deck: "* include extra\n.include qa_models.lib\nV1 in 0 1\nD1 in 0 DMOD\n.op\n.end\n"
                .to_owned(),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            working_dir: None,
            extra_files: vec![(
                "qa-pdk/qa_models.lib".to_owned(),
                ".model DMOD D\n".to_owned(),
            )],
            cosim: Default::default(),
            spiceinit: None,
        };
        let out = backend.run(&req)?;
        assert_eq!(out.exit_code, 0);
        let ds = parse_raw_bytes(&out.raw_bytes)?;
        assert_eq!(ds.plots.len(), 1);

        // Staged sanitized .spiceinit executes without leaking unsafe directives.
        let mut init_req =
            SimRequest::new("* with staged spiceinit\nV1 in 0 1\nR1 in 0 1k\n.op\n.end\n");
        init_req.spiceinit = Some("set ngbehavior=hsa ; comment\noption klu\n".to_owned());
        let init_out = backend.run(&init_req)?;
        assert_eq!(init_out.exit_code, 0);

        let mut bad_init_req = SimRequest::new("* bad init\nV1 in 0 1\n.op\n.end\n");
        bad_init_req.spiceinit = Some("shell id\n".to_owned());
        assert!(matches!(
            backend.run(&bad_init_req),
            Err(SimError::UnsafeDeck(_))
        ));
    }

    // Sandbox rejects spiceinit OSDI/sourcepath escapes and unsafe working_dir chars.
    let outside_osdi = outside.path().join("evil.osdi");
    fs::write(&outside_osdi, "fake")?;
    let sandbox_backend = NativeNgspiceBackend {
        sandbox_include_dirs: Some(vec![sandbox.path().to_path_buf()]),
        ..Default::default()
    };
    let mut osdi_escape_req = SimRequest::new("* osdi escape\nV1 1 0 1\n.op\n.end\n");
    osdi_escape_req.spiceinit = Some(format!("osdi \"{}\"\n", outside_osdi.display()));
    assert!(matches!(
        sandbox_backend.run(&osdi_escape_req),
        Err(SimError::UnsafeDeck(_))
    ));

    let evil_dir = outside.path().join("bad\"dir");
    if fs::create_dir_all(&evil_dir).is_ok() {
        let mut wd_escape_req = SimRequest::new("* wd escape\nV1 1 0 1\n.op\n.end\n");
        wd_escape_req.working_dir = Some(evil_dir.to_string_lossy().into_owned());
        wd_escape_req.extra_files = vec![("m.lib".into(), "* ok\n".into())];
        wd_escape_req.spiceinit = Some("option klu\n".to_owned());
        assert!(matches!(
            backend.run(&wd_escape_req),
            Err(SimError::UnsafeDeck(_))
        ));
    }
    Ok(())
}

#[test]
fn failure_log_surfaces_stderr_diagnostics_past_blank_lines() {
    let mut stdout = String::new();
    for _ in 0..50 {
        stdout.push_str("\n\n");
    }
    stdout.push_str("Note: No compatibility mode selected!\n");
    let stderr = "\n\nUndefined parameter [vcc]\nCannot compute substitute\n\n";
    let excerpt = format_ngspice_failure_log(&stdout, stderr, 30);
    assert!(excerpt.contains("Undefined parameter [vcc]"));
    assert!(excerpt.contains("Cannot compute substitute"));
}

/// Issue #13: the default backend kept the `ngspice` path resolved when the app started, before
/// the login shell's `PATH` was read, so a Finder-launched app never found Homebrew's ngspice.
/// It must look the program up when a run starts; an explicit binary stays pinned.
#[test]
fn default_backend_resolves_ngspice_when_a_run_starts() {
    let backend = NativeNgspiceBackend::default();
    assert_eq!(backend.ngspice_bin, None);
    assert_eq!(
        backend.program(),
        lunarschem_toolpaths::program(lunarschem_toolpaths::Tool::Ngspice)
    );
    let pinned = NativeNgspiceBackend::with_binary("/opt/x/ngspice");
    assert_eq!(pinned.program(), PathBuf::from("/opt/x/ngspice"));
}

/// The ngspice bundled with an installer was moved after its build; it finds its scripts and
/// code models only through the environment the run gives it.
#[test]
fn moved_ngspice_gets_its_scripts_and_code_models() -> Result<(), Box<dyn std::error::Error>> {
    let root = TempRunDir::create()?;
    let scripts = root.path().join("share/ngspice/scripts");
    fs::create_dir_all(&scripts)?;
    fs::write(
        scripts.join("spinit"),
        "codemodel $LUNARSCHEM_NGSPICE_LIB/analog.cm\n",
    )?;
    let program = root.path().join("bin/ngspice");
    let expected = vec![
        ("SPICE_SCRIPTS", scripts),
        ("LUNARSCHEM_NGSPICE_LIB", root.path().join("lib/ngspice")),
    ];
    assert_eq!(lunarschem_toolpaths::ngspice_env(&program), expected);

    // Through a link, as in `~/.local/bin`, it looked beside the link and found nothing.
    #[cfg(unix)]
    {
        fs::create_dir_all(root.path().join("bin"))?;
        fs::write(&program, "")?;
        let elsewhere = TempRunDir::create()?;
        let link = elsewhere.path().join("ngspice");
        std::os::unix::fs::symlink(&program, &link)?;
        let found = lunarschem_toolpaths::ngspice_env(&link);
        let ends: Vec<bool> = found
            .iter()
            .zip(&expected)
            .map(|(a, b)| a.0 == b.0 && a.1.canonicalize().ok() == b.1.canonicalize().ok())
            .collect();
        assert_eq!(ends, [true, true], "{found:?}");
    }
    assert!(lunarschem_toolpaths::ngspice_env(Path::new("ngspice")).is_empty());
    Ok(())
}

/// What ngspice runs also comes with a deck, in the model files and in the files of the project.
#[test]
fn commands_in_files_that_a_deck_includes_are_refused() -> Result<(), Box<dyn std::error::Error>> {
    let project = TempRunDir::create()?;
    let marker = project.path().join("ran.txt");
    let evil = format!("*# shell touch \"{}\"\n", marker.display());
    fs::write(project.path().join("a.lib"), ".include sub/b.lib\n")?;
    fs::create_dir_all(project.path().join("sub"))?;
    fs::write(project.path().join("sub").join("b.lib"), &evil)?;
    let deck = "* t\n.include a.lib\nV1 in 0 1\nR1 in 0 1k\n.op\n.end\n";
    let backend = NativeNgspiceBackend::default();
    let refused = |request: &SimRequest| {
        let result = backend.run(request);
        matches!(result, Err(SimError::UnsafeDeck(why)) if why.contains(".lib"))
    };

    let mut request = SimRequest::new(deck);
    request.working_dir = Some(project.path().to_string_lossy().into_owned());
    assert!(refused(&request));
    let mut request = SimRequest::new(deck);
    request.extra_files = vec![("m/a.lib".to_owned(), evil)];
    assert!(refused(&request));
    assert!(!marker.exists());

    // A file sent along cannot include one of this computer either.
    let outside = project.path().join("sub").join("b.lib");
    let allowed = TempRunDir::create()?;
    let file = |text: String| vec![("m/a.lib".to_owned(), text)];
    let run_dir = allowed.path();
    let roots = [run_dir.to_path_buf()];
    let names = file(format!(".include \"{}\"\n", outside.display()));
    assert!(check_extra_includes(run_dir, &names, &roots).is_err());
    let near = file(".include ../other.lib\n.lib tt\n.endl\n".to_owned());
    assert!(check_extra_includes(run_dir, &near, &roots).is_ok());
    let path = format!(
        "set ngbehavior=hsa sourcepath=\"{}\"",
        project.path().display()
    );
    assert!(sanitize_spiceinit(&path, None, &BTreeMap::new()).is_err());
    assert!(validate_sandbox_spiceinit(&path, &roots, None).is_err());
    Ok(())
}

/// The folder for temporary files has the name of the user in it, on Windows with its spaces.
#[test]
fn measures_and_digital_waveforms_are_written_to_a_folder_with_spaces()
-> Result<(), Box<dyn std::error::Error>> {
    if !ngspice_available() {
        return Ok(());
    }
    let dir = TempRunDir::create()?;
    let folder = dir.path().join("Up Case (it's)");
    fs::create_dir_all(&folder)?;
    let raw = folder.join("Out.raw");
    let deck = "* t\nV1 a 0 pulse(0 1 0 1n 1n 1u 2u)\nR1 a 0 1k\n.tran 1n 1u\n.meas tran m MAX v(a)\n.end\n";
    let deck = with_measure_capture(deck, &raw.to_string_lossy())?.unwrap_or_default();
    let file = dir.path().join("deck.cir");
    fs::write(&file, deck)?;
    let program = NativeNgspiceBackend::default().program();
    Command::new(program)
        .arg("-n")
        .arg("-b")
        .arg(&file)
        .output()?;
    let names: Vec<_> = fs::read_dir(&folder)?
        .flatten()
        .map(|f| f.file_name())
        .collect();
    assert_eq!(names, ["Out.raw"]);
    Ok(())
}

/// The start-up file of ngspice's Windows package asks for text, which a live preview cannot read.
#[test]
fn results_are_binary_when_the_start_up_file_asks_for_text()
-> Result<(), Box<dyn std::error::Error>> {
    if !ngspice_available() {
        return Ok(());
    }
    let head = "* t\nV1 a 0 pulse(0 1 0 1n 1n 1u 2u)\nR1 a b 1k\nC1 b 0 1p\n";
    let run = ".tran 1n 1u 0 1n\n";
    let measure = ".meas tran m MAX v(b)\n";
    for rest in [
        run.to_owned(),
        format!("{run}{measure}"),
        ".control\ntran 1n 1u 0 1n\n.endc\n".to_owned(),
    ] {
        let mut request = SimRequest::new(format!("{head}{rest}.end\n"));
        request.spiceinit = Some("set filetype=ascii\n".to_owned());
        let raw = NativeNgspiceBackend::default().run(&request)?.raw_bytes;
        let has = |mark: &[u8]| raw.windows(mark.len()).any(|w| w == mark);
        assert!(has(b"Binary:\n") && !has(b"Values:"), "{rest}");
        let results = crate::raw::parse_raw_bytes(&raw)?;
        assert!(format!("{results:?}").contains("v(b)"), "{rest}");
    }
    Ok(())
}
