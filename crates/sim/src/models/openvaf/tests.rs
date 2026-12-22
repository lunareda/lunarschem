// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[cfg(unix)]
fn write_mock_script(dir: &Path, name: &str, body: &str) -> Result<PathBuf, std::io::Error> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    fs::write(&path, body)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

#[cfg(unix)]
#[test]
fn compiles_veriloga_with_cache_hit_and_rejects_traversal() -> Result<(), Box<dyn std::error::Error>>
{
    let work = TempBuildDir::create("opv-test")?;
    let count_file = work.path().join("count.txt");
    let mock_bin = write_mock_script(
        work.path(),
        "mock_openvaf.sh",
        &format!(
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "OpenVAF 23.5.0"
  exit 0
fi
echo "1" >> "{}"
out=""
while [ $# -gt 0 ]; do
  if [ "$1" = "-o" ]; then
shift
out="$1"
  fi
  shift
done
printf "OSDI_ELF_MOCK" > "$out"
echo "compiled cleanly"
"#,
            count_file.display()
        ),
    )?;

    let allowed_dir = work.path().join("va_allowed");
    let outside_dir = work.path().join("va_outside");
    let cache_dir = work.path().join("cache");
    fs::create_dir_all(&allowed_dir)?;
    fs::create_dir_all(&outside_dir)?;

    let va_src = "module my_res(p, m); inout p, m; parameter real r = 500; analog I(p, m) <+ V(p, m) / r; endmodule\n";
    let allowed_file = allowed_dir.join("my_res.va");
    let outside_file = outside_dir.join("outside.va");
    fs::write(&allowed_file, va_src)?;
    fs::write(&outside_file, va_src)?;

    let compiler = OpenVafCompiler::with_config(OpenVafConfig {
        binary: mock_bin,
        cache_dir,
        timeout_ms: 5_000,
        allowed_source_dirs: Some(vec![allowed_dir]),
    });

    let first = compiler.compile_file(&allowed_file)?;
    assert!(!first.cache_hit);
    assert!(first.osdi_path.is_file());
    assert_eq!(first.module.name, "my_res");

    let second = compiler.compile_file(&allowed_file)?;
    assert!(second.cache_hit);
    assert_eq!(second.osdi_path, first.osdi_path);
    assert_eq!(fs::read_to_string(&count_file)?.lines().count(), 1);

    // An included file counts too: a change in it compiles the model again.
    let part = allowed_file.with_file_name("part.vams");
    fs::write(&allowed_file, format!("`include \"part.vams\"\n{va_src}"))?;
    fs::write(&part, "`define G 1\n")?;
    let with_part = compiler.compile_file(&allowed_file)?;
    fs::write(&part, "`define G 2\n")?;
    let changed = compiler.compile_file(&allowed_file)?;
    assert!(!changed.cache_hit && changed.cache_key != with_part.cache_key);
    let climbing = format!("`include \"../va_outside/outside.va\"\n{va_src}");
    fs::write(&allowed_file, climbing)?;
    assert!(compiler.compile_file(&allowed_file).is_err());

    assert!(matches!(
        compiler.compile_file(&outside_file),
        Err(SimError::UnsafeDeck(_))
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn surfaces_compiler_failure_and_timeout() -> Result<(), Box<dyn std::error::Error>> {
    let work = TempBuildDir::create("opv-err-test")?;
    let fail_bin = write_mock_script(
        work.path(),
        "fail_openvaf.sh",
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"OpenVAF 23.5\"; exit 0; fi\nprintf \"\\033[1m\\033[31msyntax\\033[0m error at line 3\" >&2\nexit 1\n",
    )?;
    let slow_bin = write_mock_script(
        work.path(),
        "slow_openvaf.sh",
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"OpenVAF 23.5\"; exit 0; fi\nsleep 2\n",
    )?;

    let va = "module m(p, m); inout p, m; analog I(p, m) <+ 0; endmodule\n";
    let failing = OpenVafCompiler::with_config(OpenVafConfig {
        binary: fail_bin,
        cache_dir: work.path().join("c1"),
        timeout_ms: 2_000,
        allowed_source_dirs: None,
    });
    assert!(matches!(
        failing.compile_source(va, "m"),
        Err(SimError::ExecutionFailed(msg)) if msg.contains("syntax error")
    ));

    let slow = OpenVafCompiler::with_config(OpenVafConfig {
        binary: slow_bin,
        cache_dir: work.path().join("c2"),
        timeout_ms: 150,
        allowed_source_dirs: None,
    });
    assert!(matches!(
        slow.compile_source(va, "m"),
        Err(SimError::Timeout { .. })
    ));
    Ok(())
}
