// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempTestDir(PathBuf);

impl TempTestDir {
    fn new() -> Result<Self, String> {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = env::temp_dir().join(format!(
            "lunarschem-pdk-test-{}-{seq}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).map_err(|e| format!("create temp dir: {e}"))?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn discovers_pdk_root_and_lazily_loads_symbols() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempTestDir::new()?;
    let tech = tmp.path().join("sky130A").join("libs.tech");
    let sky_xschem = tech.join("xschem").join("sky130_fd_pr");
    let sky_models = tech.join("ngspice");
    let extra_dir = tmp.path().join("custom_lib");
    fs::create_dir_all(&sky_xschem)?;
    fs::create_dir_all(&sky_models)?;
    fs::create_dir_all(&extra_dir)?;

    fs::write(
        sky_xschem.join("nfet_01v8.sym"),
        "v {xschem version=3.4.8 file_version=1.2}\nG {}\nK {type=nmos\nformat=\"@name @pinlist sky130_fd_pr__nfet_01v8\"}\nV {}\nS {}\nE {}\nB 5 -2.5 -2.5 2.5 2.5 {name=D dir=inout}\n",
    )?;
    fs::write(
        extra_dir.join("my_part.lsym"),
        "(lunarschem_sym (version 1) (prop \"type\" \"resistor\") (prop \"description\" \"Custom resistor\") (pin \"P\" (dir inout) (at 0 -10)))\n",
    )?;

    let provider = NativeLibraryProvider::discover_with_env(
        Some(tmp.path()),
        None,
        std::slice::from_ref(&extra_dir),
        None,
    );

    assert_eq!(provider.libraries().len(), 2);
    assert_eq!(provider.entries().len(), 2);
    let pdk_env = provider.pdk_environment();
    assert_eq!(
        pdk_env.vars.get("SKYWATER_MODELS").map(String::as_str),
        Some(sky_models.to_string_lossy().as_ref())
    );

    let loaded = provider
        .load_symbol("sky130_fd_pr/nfet_01v8.sym")
        .map_err(|e| format!("load failed: {e}"))?;
    let (key, sym) = loaded.ok_or("expected nfet symbol")?;
    assert_eq!(key, "sky130_fd_pr/nfet_01v8.sym");
    assert_eq!(sym.pins.len(), 1);

    // The same folder handed over as a library, as the downloaded pack is, stands in for a
    // `$PDK_ROOT` that is not set, and does not replace one that is.
    let root = tmp.path().to_string_lossy().into_owned();
    let folder = [tmp.path().to_path_buf()];
    let as_pack = NativeLibraryProvider::discover_with_env(None, None, &folder, None);
    assert_eq!(as_pack.pdk_environment().vars.get("PDK_ROOT"), Some(&root));
    assert_eq!(as_pack.libraries()[0].kind, LibraryKind::Pdk);
    let own = NativeLibraryProvider::discover_with_env(Some(&extra_dir), None, &folder, None);
    let own_root = extra_dir.to_string_lossy().into_owned();
    let own_env = own.pdk_environment();
    assert_eq!(own_env.vars.get("PDK_ROOT"), Some(&own_root));
    // Its own PDKs are not in there, so a sheet that names one is sent to the pack.
    assert_eq!(own_env.other_roots.get("sky130A"), Some(&root));

    let custom = provider
        .load_symbol("my_part")
        .map_err(|e| format!("load failed: {e}"))?;
    assert!(custom.is_some());
    Ok(())
}
