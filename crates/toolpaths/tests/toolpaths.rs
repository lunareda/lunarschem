// SPDX-License-Identifier: GPL-3.0-or-later
//! The precedence rule and path expansion, without touching the real environment.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lunarschem_toolpaths::search::{file_names, guide_dirs, parse_marked_env};
use lunarschem_toolpaths::{Layer, Source, Tool, ToolPaths, expand_path};

fn layer(tool: Tool, value: &str) -> BTreeMap<Tool, String> {
    BTreeMap::from([(tool, value.to_owned())])
}

#[test]
fn each_layer_wins_over_the_ones_below_it() {
    let env = |name: &str| (name == "NGSPICE_BIN").then(|| "/env/ngspice".to_owned());
    let find = |name: &str| (name == "ngspice").then(|| PathBuf::from("/auto/ngspice"));
    let mut paths = ToolPaths::new();

    let got = |p: &ToolPaths| p.resolve_with(Tool::Ngspice, &env, &find);
    let r = paths.resolve_with(Tool::Ngspice, &|_| None, &find);
    assert_eq!(
        r.map(|r| (r.path, r.source)),
        Some((PathBuf::from("/auto/ngspice"), Source::Auto))
    );
    assert_eq!(got(&paths).map(|r| r.source), Some(Source::Env));

    paths.set_layer(Layer::Preferences, layer(Tool::Ngspice, "/prefs/ngspice"));
    assert_eq!(got(&paths).map(|r| r.source), Some(Source::Preferences));
    paths.set_layer(Layer::Workspace, layer(Tool::Ngspice, "/ws/ngspice"));
    assert_eq!(got(&paths).map(|r| r.source), Some(Source::Workspace));
    paths.set_layer(Layer::Local, layer(Tool::Ngspice, "/local/ngspice"));
    assert_eq!(got(&paths).map(|r| r.source), Some(Source::Local));
    paths.set_layer(Layer::CommandLine, layer(Tool::Ngspice, "/cli/ngspice"));
    let top = got(&paths);
    assert_eq!(
        top.map(|r| (r.path, r.source)),
        Some((PathBuf::from("/cli/ngspice"), Source::CommandLine))
    );

    // A blank value clears the layer, so the next one shows through again.
    paths.set_layer(Layer::CommandLine, layer(Tool::Ngspice, "  "));
    assert_eq!(got(&paths).map(|r| r.source), Some(Source::Local));
}

#[test]
fn bundled_acts_as_lowest_priority_fallback() {
    let mut paths = ToolPaths::new();
    paths.set_bundled(BTreeMap::from([(
        Tool::Ngspice,
        PathBuf::from("/app/Resources/ngspice/bin/ngspice"),
    )]));

    let r = paths.resolve_with(Tool::Ngspice, &|_| None, &|_| None);
    assert_eq!(
        r.map(|r| (r.path, r.source)),
        Some((
            PathBuf::from("/app/Resources/ngspice/bin/ngspice"),
            Source::Bundled
        ))
    );

    // Auto-detected system/PATH binary wins over Bundled.
    let r = paths.resolve_with(Tool::Ngspice, &|_| None, &|name| {
        (name == "ngspice").then(|| PathBuf::from("/opt/homebrew/bin/ngspice"))
    });
    assert_eq!(
        r.map(|r| (r.path, r.source)),
        Some((PathBuf::from("/opt/homebrew/bin/ngspice"), Source::Auto))
    );
}

#[test]
fn bare_names_are_looked_up_and_a_missing_tool_has_no_source() {
    let find = |name: &str| (name == "ngspice-45").then(|| PathBuf::from("/opt/bin/ngspice-45"));
    let mut paths = ToolPaths::new();
    paths.set_layer(Layer::Workspace, layer(Tool::Ngspice, "ngspice-45"));
    let r = paths.resolve_with(Tool::Ngspice, &|_| None, &find);
    assert_eq!(
        r.map(|r| r.path),
        Some(PathBuf::from("/opt/bin/ngspice-45"))
    );
    // Nothing names it and nothing finds it: no answer, so nothing claims "found automatically"
    // (issue #10).
    assert_eq!(paths.resolve_with(Tool::Openvaf, &|_| None, &find), None);
    assert_eq!(
        Tool::from_key("ngspice-scripts"),
        Some(Tool::NgspiceScripts)
    );
}

/// Issue #9: the ngspice folders are found next to the ngspice in use, and `PDK_ROOT` comes
/// from the login shell or, failing that, from where PDK installers put PDKs.
/// A tool runs in the folder of the design, where a path from the current folder leads nowhere.
#[test]
fn a_path_from_the_current_folder_works_from_any_other() -> std::io::Result<()> {
    let here = std::env::current_dir()?;
    let mut paths = ToolPaths::new();
    let mut got = |tool, value: &str| {
        paths.set_layer(Layer::CommandLine, layer(tool, value));
        let found = paths.resolve_with(tool, &|_| None, &|_| None);
        found.map(|r| r.path).unwrap_or_default()
    };
    for value in ["bin/ngspice", "./bin/ngspice"] {
        assert_eq!(got(Tool::Ngspice, value), here.join("bin").join("ngspice"));
    }
    assert_eq!(got(Tool::PdkRoot, "pdks"), here.join("pdks"));
    assert_eq!(got(Tool::PdkRoot, "/pdks"), PathBuf::from("/pdks"));
    assert_eq!(got(Tool::Ngspice, "ngspice"), PathBuf::from("ngspice"));
    Ok(())
}

#[test]
fn folders_are_found_next_to_ngspice_and_pdk_root_from_login_shell_or_home() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!("lunarschem_toolpaths_{nanos}"));
    let prefix = root.join("prefix");
    let scripts = prefix.join("share/ngspice/scripts");
    let libs = prefix.join("lib/ngspice");
    let home = root.join("home");
    for dir in [
        &prefix.join("bin"),
        &scripts,
        &libs,
        &home.join("pdks/sky130A"),
    ] {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string()).ok();
    }
    std::fs::write(prefix.join("bin/ngspice"), "").ok();
    std::fs::write(scripts.join("spinit"), "").ok();
    std::fs::write(libs.join("analog.cm"), "").ok();
    let ngspice = prefix.join("bin/ngspice");
    let find = |name: &str| (name == "ngspice").then(|| ngspice.clone());
    let home_text = home.to_string_lossy().into_owned();
    let env = |name: &str| (name == "HOME").then(|| home_text.clone());

    let mut paths = ToolPaths::new();
    let got = |p: &ToolPaths, tool| {
        p.resolve_with(tool, &env, &find)
            .map(|r| (r.path, r.source))
    };
    assert_eq!(
        got(&paths, Tool::NgspiceScripts),
        Some((scripts.clone(), Source::Auto))
    );
    assert_eq!(got(&paths, Tool::NgspiceLibs), Some((libs, Source::Auto)));
    assert_eq!(
        got(&paths, Tool::PdkRoot),
        Some((home.join("pdks"), Source::Auto))
    );

    // The login shell's PDK_ROOT wins over the guess, and is labelled as such.
    paths.set_login_env(BTreeMap::from([(
        "PDK_ROOT".to_owned(),
        "/srv/pdks".to_owned(),
    )]));
    assert_eq!(
        got(&paths, Tool::PdkRoot),
        Some((PathBuf::from("/srv/pdks"), Source::LoginShell))
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn paths_expand_home_variables_and_relative_parts() {
    let env = |name: &str| match name {
        "HOME" => Some("/home/me".to_owned()),
        "TOOLS" => Some("/opt/tools".to_owned()),
        _ => None,
    };
    let base = Some(Path::new("/work/ws"));
    assert_eq!(
        expand_path("~/bin/ngspice", base, &env),
        Ok(PathBuf::from("/home/me/bin/ngspice"))
    );
    assert_eq!(
        expand_path("$TOOLS/ghdl", base, &env),
        Ok(PathBuf::from("/opt/tools/ghdl"))
    );
    assert_eq!(
        expand_path("${TOOLS}x/a", base, &env),
        Ok(PathBuf::from("/opt/toolsx/a"))
    );
    assert_eq!(
        expand_path("libs/analog", base, &env),
        Ok(PathBuf::from("/work/ws/libs/analog"))
    );
    assert_eq!(expand_path("a$$b", None, &env), Ok(PathBuf::from("a$b")));
    let err = expand_path("$NOPE/x", base, &env);
    assert!(err.is_err_and(|e| e.contains("NOPE")));
}

#[test]
fn login_shell_output_keeps_only_the_marked_variables() {
    let text = "Welcome!\n<<FSENV>>PATH=/usr/bin:/opt/homebrew/bin\0PDK_ROOT=/home/me/pdks\0X=a=b\0<<END>>";
    let vars = parse_marked_env(text).unwrap_or_default();
    assert_eq!(
        vars.get("PATH").map(String::as_str),
        Some("/usr/bin:/opt/homebrew/bin")
    );
    assert_eq!(
        vars.get("PDK_ROOT").map(String::as_str),
        Some("/home/me/pdks")
    );
    assert_eq!(vars.get("X").map(String::as_str), Some("a=b"));
    assert_eq!(parse_marked_env("no markers"), None);
}

/// Windows programs have names of their own, and `ngspice.exe` opens a window that waits for the
/// user: with it, `sim-bridge` never started.
#[cfg(windows)]
#[test]
fn windows_program_names_are_found_and_ngspice_is_the_console_one() {
    let find = |name: &str| {
        ["ngspice", "ngspice_con", "klayout_app", "openvaf-r"]
            .contains(&name)
            .then(|| PathBuf::from(format!("C:\\tools\\{name}.exe")))
    };
    let paths = ToolPaths::new();
    let got = |tool| paths.resolve_with(tool, &|_| None, &find).map(|r| r.path);
    for (tool, name) in [
        (Tool::Ngspice, "ngspice_con"),
        (Tool::Klayout, "klayout_app"),
        (Tool::Openvaf, "openvaf-r"),
    ] {
        let program = PathBuf::from(format!("C:\\tools\\{name}.exe"));
        assert_eq!(got(tool), Some(program));
    }

    // A path that names the windowed program uses the console one beside it.
    let dir = std::env::temp_dir().join(format!("lunarschem_twin_{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
    std::fs::write(dir.join("ngspice_con.exe"), "").ok();
    let named = dir.join("ngspice.exe").to_string_lossy().into_owned();
    let env = |name: &str| (name == "NGSPICE_BIN").then(|| named.clone());
    let twin = paths.resolve_with(Tool::Ngspice, &env, &find);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(twin.map(|r| r.path), Some(dir.join("ngspice_con.exe")));
}

/// On Linux and macOS the program of the OpenVAF releases was not found under its own name, and
/// neither was the Netgen of Debian and Ubuntu.
#[test]
fn a_tool_is_found_by_the_name_its_package_uses() {
    for (tool, package_name) in [(Tool::Openvaf, "openvaf-r"), (Tool::Netgen, "netgen-lvs")] {
        let program = PathBuf::from("/opt/tools").join(package_name);
        let find = |name: &str| (name == package_name).then(|| program.clone());
        let found = ToolPaths::new().resolve_with(tool, &|_| None, &find);
        assert_eq!(found.map(|r| r.path), Some(program.clone()));
    }
}

/// The command line of the installer and the archives never looked for the ngspice beside it, and
/// started through a link in `~/.local/bin` it looked beside the link.
#[test]
fn the_ngspice_beside_the_program_is_found() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lunarschem-bundled-{}", std::process::id()));
    let root = dir.join("ngspice");
    std::fs::create_dir_all(root.join("bin"))?;
    std::fs::create_dir_all(root.join("share/ngspice/scripts"))?;
    assert!(lunarschem_toolpaths::bundled_beside(&dir).is_empty());
    let name = if cfg!(windows) {
        "bin/ngspice_con.exe"
    } else {
        "bin/ngspice"
    };
    std::fs::write(root.join(name), "")?;
    let found = lunarschem_toolpaths::bundled_beside(&dir);
    #[cfg(unix)]
    {
        let links = dir.join("links");
        std::fs::create_dir_all(&links)?;
        std::fs::write(dir.join("lunarschem-cli"), "")?;
        std::os::unix::fs::symlink(dir.join("lunarschem-cli"), links.join("lunarschem-cli"))?;
        let linked = lunarschem_toolpaths::bundled_with(&links.join("lunarschem-cli"));
        assert!(linked.contains_key(&Tool::Ngspice));
    }
    std::fs::remove_dir_all(&dir)?;
    assert_eq!(found.get(&Tool::Ngspice), Some(&root.join(name)));
    assert!(found.contains_key(&Tool::NgspiceScripts));
    Ok(())
}

/// A program that prints much waits until someone has read it.
#[cfg(unix)]
#[test]
fn the_version_of_a_program_that_prints_much_is_found() {
    let sh = Path::new("/bin/sh");
    let script = "echo tool version 4; i=0; while [ $i -lt 9000 ]; do echo 0123456789abcdef; i=$((i+1)); done";
    let limit = std::time::Duration::from_secs(20);
    let version = lunarschem_toolpaths::probe::probe_version(sh, &["-c", script], limit);
    assert_eq!(version.as_deref(), Some("tool version 4"));
}

#[test]
fn preferences_override_expands_tilde_and_resolves_program_inside_directory()
-> Result<(), Box<dyn std::error::Error>> {
    let dir =
        std::env::temp_dir().join(format!("lunarschem_toolpaths_tilde_{}", std::process::id()));
    let bin_dir = dir.join(".local/opt/verible/bin");
    let py_dir = dir.join(".local/opt/cocotb/bin");
    std::fs::create_dir_all(&bin_dir)?;
    std::fs::create_dir_all(&py_dir)?;
    let verible_name = if cfg!(windows) {
        "verible-verilog-format.exe"
    } else {
        "verible-verilog-format"
    };
    let verible_bin = bin_dir.join(verible_name);
    let python_bin = py_dir.join("python");
    std::fs::write(&verible_bin, "#!/bin/sh\n")?;
    std::fs::write(&python_bin, "#!/bin/sh\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&verible_bin, std::fs::Permissions::from_mode(0o755))?;
        std::fs::set_permissions(&python_bin, std::fs::Permissions::from_mode(0o755))?;
    }

    let mut paths = ToolPaths::new();
    paths.set_layer(
        Layer::Preferences,
        BTreeMap::from([
            (Tool::Python, "~/.local/opt/cocotb/bin/python".to_owned()),
            (Tool::Verible, "~/.local/opt/verible/bin".to_owned()),
        ]),
    );
    let home = dir.to_string_lossy().into_owned();
    let env = |k: &str| (k == "HOME").then(|| home.clone());
    let no_find = |_: &str| None;

    let py = paths
        .resolve_with(Tool::Python, &env, &no_find)
        .ok_or("python not resolved")?;
    assert_eq!(py.path, python_bin);
    assert_eq!(py.source, Source::Preferences);

    let verible = paths
        .resolve_with(Tool::Verible, &env, &no_find)
        .ok_or("verible not resolved")?;
    assert_eq!(verible.path, verible_bin);
    assert_eq!(verible.source, Source::Preferences);

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn the_programs_of_the_windows_guide_are_found_where_it_puts_them() {
    let tools = Path::new("Tools");
    let dirs = guide_dirs(tools);
    for (name, place) in [
        ("iverilog", "iverilog/bin/iverilog.exe"),
        ("vvp", "iverilog/bin/vvp.exe"),
        ("verilator_bin", "verilator/bin/verilator_bin.exe"),
        ("openvaf-r", "OpenVAF/openvaf-r.exe"),
        ("magic", "layout/magic.cmd"),
        ("netgen", "layout/netgen.cmd"),
        ("yosys", "yosys.cmd"),
    ] {
        let names = file_names(name, true);
        let mut tried = dirs
            .iter()
            .flat_map(|dir| names.iter().map(|n| dir.join(n)));
        let wanted = tools.join(place);
        assert!(tried.any(|path| path == wanted), "{place}");
    }
    // Elsewhere a `.cmd` file is nothing to start.
    assert_eq!(file_names("yosys", false), ["yosys", "yosys.exe"]);
}
