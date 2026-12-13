// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[cfg(unix)]
fn write_mock_cc(dir: &Path, count_file: &Path) -> Result<PathBuf, std::io::Error> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("mock_cc.sh");
    let script = format!(
        r#"#!/bin/sh
echo "1" >> "{}"
out=""
while [ $# -gt 0 ]; do
  if [ "$1" = "-o" ]; then
shift
out="$1"
  fi
  shift
done
printf "CM_BINARY" > "$out"
echo "built cm"
"#,
        count_file.display()
    );
    fs::write(&path, script)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

#[cfg(unix)]
#[test]
fn compiles_xspice_cm_with_cache_and_enforces_allowed_dirs()
-> Result<(), Box<dyn std::error::Error>> {
    let work = TempBuildDir::create("xspice-test")?;
    let count_file = work.path().join("cc_count.txt");
    let mock_cc = write_mock_cc(work.path(), &count_file)?;
    let allowed_dir = work.path().join("models");
    let outside_dir = work.path().join("other");
    let cache_dir = work.path().join("cm_cache");
    fs::create_dir_all(&allowed_dir)?;
    fs::create_dir_all(&outside_dir)?;

    let src_ok = allowed_dir.join("gain.c");
    let src_bad = outside_dir.join("gain.c");
    fs::write(&src_ok, "void gain_fn(void) {}\n")?;
    fs::write(&src_bad, "void gain_fn(void) {}\n")?;

    let no_dirs = XspiceCmCompiler::with_config(XspiceCmConfig {
        compiler: mock_cc.clone(),
        extra_flags: Vec::new(),
        cache_dir: cache_dir.clone(),
        timeout_ms: 5_000,
        allowed_source_dirs: Vec::new(),
    });
    assert!(matches!(
        no_dirs.compile_source_file(&src_ok, "my_gain"),
        Err(SimError::UnsafeDeck(_))
    ));

    let compiler = XspiceCmCompiler::with_config(XspiceCmConfig {
        compiler: mock_cc,
        extra_flags: vec!["-O2".to_owned()],
        cache_dir,
        timeout_ms: 5_000,
        allowed_source_dirs: vec![allowed_dir],
    });
    assert!(matches!(
        compiler.compile_source_file(&src_bad, "my_gain"),
        Err(SimError::UnsafeDeck(_))
    ));

    let first = compiler.compile_source_file(&src_ok, "my_gain")?;
    assert!(!first.cache_hit);
    assert!(first.cm_path.is_file());
    let second = compiler.compile_source_file(&src_ok, "my_gain")?;
    assert!(second.cache_hit);
    assert_eq!(second.cm_path, first.cm_path);
    assert_eq!(fs::read_to_string(&count_file)?.lines().count(), 1);
    Ok(())
}
