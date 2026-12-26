// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn parses_sim_cli_flags_for_ac_tran_and_raw() -> Result<(), String> {
    let ac = parse_sim_args(&[
        "rc.cir".into(),
        "--ac".into(),
        "dec".into(),
        "20".into(),
        "10".into(),
        "10Meg".into(),
        "--plot".into(),
        "bode.png".into(),
        "--measure".into(),
        "v(out)".into(),
        "--json".into(),
    ])?;
    assert_eq!(ac.config.mode, AnalysisMode::Ac);
    assert_eq!(ac.width, 800);
    assert!(ac.json_output);

    let raw = parse_sim_args(&["--raw".into(), "out.raw".into(), "--op-summary".into()])?;
    assert_eq!(raw.raw_input, Some(PathBuf::from("out.raw")));
    assert!(raw.op_summary);

    assert!(parse_sim_args(&["a.cir".into(), "--raw".into(), "b.raw".into()]).is_err());
    assert!(parse_sim_args(&[]).is_err());
    Ok(())
}

#[test]
fn parses_multi_corner_streaming_and_validates_corner_flags() -> Result<(), String> {
    let corners_parsed = parse_sim_args(&[
        "amp.cir".into(),
        "--corner".into(),
        "tt:27:tt".into(),
        "--corner".into(),
        "ff:-40:ff".into(),
        "--corner".into(),
        "ss:125:ss".into(),
        "--plot".into(),
        "corners.svg".into(),
        "--measure".into(),
        "v(out)".into(),
        "--json".into(),
    ])?;
    assert_eq!(corners_parsed.corners.len(), 3);
    assert_eq!(corners_parsed.corners[0].name, "tt");
    assert_eq!(corners_parsed.corners[0].temp_c, Some(27.0));
    assert_eq!(corners_parsed.corners[0].lib_section.as_deref(), Some("tt"));
    assert_eq!(corners_parsed.corners[1].name, "ff");
    assert_eq!(corners_parsed.corners[1].temp_c, Some(-40.0));
    assert_eq!(corners_parsed.corners[1].lib_section.as_deref(), Some("ff"));
    assert_eq!(corners_parsed.corners[2].name, "ss");
    assert_eq!(corners_parsed.corners[2].temp_c, Some(125.0));
    assert_eq!(corners_parsed.corners[2].lib_section.as_deref(), Some("ss"));

    let stream_parsed = parse_sim_args(&[
        "--raw".into(),
        "tt.raw".into(),
        "--max-points".into(),
        "16".into(),
        "--signals".into(),
        "v(out), i(r1)".into(),
        "--overlay-raw".into(),
        "ff.raw".into(),
        "--plot".into(),
        "overlay.svg".into(),
        "--measure".into(),
        "v(out)".into(),
        "--json".into(),
    ])?;
    assert_eq!(stream_parsed.raw_input, Some(PathBuf::from("tt.raw")));
    assert_eq!(stream_parsed.max_points, Some(16));
    assert_eq!(
        stream_parsed.signals_filter,
        vec!["v(out)".to_owned(), "i(r1)".to_owned()]
    );
    assert_eq!(stream_parsed.overlay_raws, vec![PathBuf::from("ff.raw")]);

    // Reject combining `--corner` and `--raw`, `--max-points 0`, and invalid corners.
    assert!(
        parse_sim_args(&[
            "--raw".into(),
            "tt.raw".into(),
            "--corner".into(),
            "tt:27:tt".into(),
        ])
        .is_err()
    );
    assert!(
        parse_sim_args(&[
            "--raw".into(),
            "tt.raw".into(),
            "--max-points".into(),
            "0".into()
        ])
        .is_err()
    );
    assert!(parse_sim_args(&["amp.cir".into(), "--corner".into(), "tt:abc:tt".into()]).is_err());
    assert!(parse_sim_args(&["amp.cir".into(), "--corner".into(), "tt:-500:tt".into()]).is_err());
    Ok(())
}

#[test]
fn sanitizes_corner_names_and_resolves_corner_output_paths() {
    assert_eq!(sanitize_corner_filename("../../etc/passwd"), "etc_passwd");
    assert_eq!(sanitize_corner_filename("tt; !whoami"), "tt_whoami");
    assert_eq!(sanitize_corner_filename(""), "corner");
    assert_eq!(sanitize_corner_filename("tt-27C_fast"), "tt-27C_fast");

    let dir_target = Path::new("/tmp/corner_out/");
    assert_eq!(
        resolve_corner_output_path(dir_target, "tt:27", 3, "raw"),
        PathBuf::from("/tmp/corner_out/tt_27.raw")
    );

    let single_file = Path::new("/tmp/single.cir");
    assert_eq!(
        resolve_corner_output_path(single_file, "tt", 1, "cir"),
        PathBuf::from("/tmp/single.cir")
    );

    let multi_file = Path::new("/tmp/decks/run.cir");
    assert_eq!(
        resolve_corner_output_path(multi_file, "ff_high", 3, "cir"),
        PathBuf::from("/tmp/decks/run_ff_high.cir")
    );
}
