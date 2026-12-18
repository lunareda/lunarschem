// SPDX-License-Identifier: GPL-3.0-or-later
//! The precedence rule and path expansion, without touching the real environment.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ferroschem_toolpaths::search::parse_marked_path;
use ferroschem_toolpaths::{Layer, Source, Tool, ToolPaths, expand_path};

fn layer(tool: Tool, value: &str) -> BTreeMap<Tool, String> {
    BTreeMap::from([(tool, value.to_owned())])
}

#[test]
fn each_layer_wins_over_the_ones_below_it() {
    let env = |name: &str| (name == "NGSPICE_BIN").then(|| "/env/ngspice".to_owned());
    let find = |name: &str| Some(PathBuf::from(format!("/auto/{name}")));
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
        Some(PathBuf::from(format!("/opt/homebrew/bin/{name}")))
    });
    assert_eq!(
        r.map(|r| (r.path, r.source)),
        Some((PathBuf::from("/opt/homebrew/bin/ngspice"), Source::Auto))
    );
}

#[test]
fn bare_names_are_looked_up_and_folders_are_not_auto_detected() {
    let find = |name: &str| (name == "ngspice-45").then(|| PathBuf::from("/opt/bin/ngspice-45"));
    let mut paths = ToolPaths::new();
    paths.set_layer(Layer::Workspace, layer(Tool::Ngspice, "ngspice-45"));
    let r = paths.resolve_with(Tool::Ngspice, &|_| None, &find);
    assert_eq!(
        r.map(|r| r.path),
        Some(PathBuf::from("/opt/bin/ngspice-45"))
    );
    // A folder tool with nothing set has no automatic answer.
    assert_eq!(
        paths.resolve_with(Tool::NgspiceScripts, &|_| None, &find),
        None
    );
    assert_eq!(
        Tool::from_key("ngspice-scripts"),
        Some(Tool::NgspiceScripts)
    );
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
fn login_shell_output_keeps_only_the_marked_path() {
    let text = "Welcome!\n<<FSPATH>>/usr/bin:/opt/homebrew/bin<<END>>";
    assert_eq!(
        parse_marked_path(text),
        Some(vec![
            PathBuf::from("/usr/bin"),
            PathBuf::from("/opt/homebrew/bin")
        ])
    );
    assert_eq!(parse_marked_path("no markers"), None);
}
