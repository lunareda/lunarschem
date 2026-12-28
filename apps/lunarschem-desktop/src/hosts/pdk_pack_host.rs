// SPDX-License-Identifier: GPL-3.0-or-later
//! Background download, verification, extraction, and local disk caching of
//! opt-in lazy-loaded PDK packs (such as `sky130-core`).

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use lunarschem_engine::{PdkPackStatus, builtin_pdk_packs, find_pdk_pack, unpack_pdk_pack_zip};
use lunarschem_ui_egui::{LunarSchemUi, NativeLibraryProvider};

type Wake = Arc<Mutex<Box<dyn Fn() + Send + Sync>>>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_PACK_ZIP_BYTES: u64 = 32 * 1024 * 1024;
const MAX_REDIRECTS: u32 = 5;
/// Time between two reports of how far a download is.
const REPORT_EVERY: Duration = Duration::from_millis(100);

/// Managed local cache directory `<prefs_dir>/pdks/<pack_id>` on Desktop.
#[must_use]
pub(crate) fn pack_dir(prefs_path: Option<&Path>, pack_id: &str) -> Option<PathBuf> {
    let base = prefs_path.and_then(Path::parent)?;
    Some(base.join("pdks").join(pack_id))
}

/// Inspect existing managed PDK packs on disk, return any extra `--lib` roots to
/// append after user/workspace `$PDK_ROOT` libraries, and update `ui` status.
pub(crate) fn detect_installed_packs(
    ui: &mut LunarSchemUi,
    prefs_path: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for spec in builtin_pdk_packs() {
        let Some(root) = pack_dir(prefs_path, spec.id) else {
            continue;
        };
        let pdk_root = root.join(spec.pdk_name);
        if !pdk_root.is_dir() {
            continue;
        }
        let (symbols, models) = count_pack_files(&pdk_root);
        if symbols > 0 || models > 0 {
            dirs.push(root);
            ui.set_pdk_pack_status(
                spec.id,
                PdkPackStatus::Installed {
                    symbol_count: symbols,
                    model_count: models,
                    source: "cached pack".to_owned(),
                },
            );
        }
    }
    dirs
}

fn count_pack_files(dir: &Path) -> (usize, usize) {
    let mut sym = 0usize;
    let mut mdl = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                let lower = ext.to_ascii_lowercase();
                if matches!(lower.as_str(), "sym" | "lsym" | "fsym") {
                    sym = sym.saturating_add(1);
                } else if matches!(lower.as_str(), "spice" | "lib" | "inc" | "mod" | "cir") {
                    mdl = mdl.saturating_add(1);
                }
            }
        }
    }
    (sym, models_nonzero_min(mdl))
}

const fn models_nonzero_min(v: usize) -> usize {
    v
}

struct PackWorkerEvent {
    pack_id: String,
    status: PdkPackStatus,
    extra_dirs: Vec<PathBuf>,
    toast_error: Option<String>,
}

/// Asynchronous worker host for downloading, verifying, and removing optional PDK packs.
pub(crate) struct DesktopPdkPackHost {
    tx: mpsc::Sender<PackWorkerEvent>,
    rx: mpsc::Receiver<PackWorkerEvent>,
    wake: Wake,
}

impl DesktopPdkPackHost {
    #[must_use]
    pub(crate) fn new(wake: Wake) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx, wake }
    }

    /// Spawn a background worker thread to download and unpack `pack_id`.
    pub(crate) fn install(&self, pack_id: String, prefs_path: Option<PathBuf>) {
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            let send = |ev| {
                let _ = tx.send(ev);
                if let Ok(cb) = wake.lock() {
                    cb();
                }
            };
            let progress = |received, total| {
                send(PackWorkerEvent {
                    pack_id: pack_id.clone(),
                    status: PdkPackStatus::Downloading { received, total },
                    extra_dirs: Vec::new(),
                    toast_error: None,
                });
            };
            send(run_install(&pack_id, prefs_path.as_deref(), &progress));
        });
    }

    /// Remove any managed cached files for `pack_id` and refresh library status.
    pub(crate) fn remove(
        &self,
        pack_id: &str,
        ui: &mut LunarSchemUi,
        prefs_path: Option<&Path>,
        user_lib_dirs: &[PathBuf],
    ) {
        if let Some(dir) = pack_dir(prefs_path, pack_id)
            && dir.exists()
        {
            let _ = fs::remove_dir_all(&dir);
        }
        let mut combined = user_lib_dirs.to_vec();
        combined.extend(detect_installed_packs(ui, prefs_path));
        let provider = Arc::new(NativeLibraryProvider::discover(&combined));
        ui.set_library_provider(Some(provider));
        ui.set_pdk_pack_status(pack_id, PdkPackStatus::NotInstalled);
    }

    /// Drain finished install jobs, refresh library providers cleanly, and notify UI.
    pub(crate) fn pump(&self, ui: &mut LunarSchemUi, user_lib_dirs: &[PathBuf]) -> usize {
        let mut count = 0usize;
        while let Ok(ev) = self.rx.try_recv() {
            count = count.saturating_add(1);
            if !ev.extra_dirs.is_empty() {
                let mut combined = user_lib_dirs.to_vec();
                combined.extend(ev.extra_dirs);
                let provider = Arc::new(NativeLibraryProvider::discover(&combined));
                ui.set_library_provider(Some(provider));
            }
            if let Some(err) = ev.toast_error {
                ui.report_error(err);
            }
            ui.set_pdk_pack_status(&ev.pack_id, ev.status);
        }
        count
    }
}

/// Download and unpack `pack_id`. `progress` is told the bytes received and their total.
fn run_install(
    pack_id: &str,
    prefs_path: Option<&Path>,
    progress: &dyn Fn(u64, u64),
) -> PackWorkerEvent {
    let Some(spec) = find_pdk_pack(pack_id) else {
        return PackWorkerEvent {
            pack_id: pack_id.to_owned(),
            status: PdkPackStatus::Error(format!("unknown PDK pack `{pack_id}`")),
            extra_dirs: Vec::new(),
            toast_error: None,
        };
    };
    let Some(dest_dir) = pack_dir(prefs_path, spec.id) else {
        return PackWorkerEvent {
            pack_id: spec.id.to_owned(),
            status: PdkPackStatus::Error("no local app data folder available for PDK cache".into()),
            extra_dirs: Vec::new(),
            toast_error: None,
        };
    };

    let override_url = std::env::var("LUNARSCHEM_PDK_PACK_URL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let url = override_url.as_deref().unwrap_or(spec.desktop_url);

    let bytes = match fetch_pack_bytes(url, progress) {
        Ok(b) => b,
        Err(err) => {
            return PackWorkerEvent {
                pack_id: spec.id.to_owned(),
                status: PdkPackStatus::Error(err.clone()),
                extra_dirs: Vec::new(),
                toast_error: Some(err),
            };
        }
    };

    let unpacked = match unpack_pdk_pack_zip(&bytes, spec.expected_sha256) {
        Ok(u) => u,
        Err(err) => {
            return PackWorkerEvent {
                pack_id: spec.id.to_owned(),
                status: PdkPackStatus::Error(err.clone()),
                extra_dirs: Vec::new(),
                toast_error: Some(err),
            };
        }
    };

    if let Err(err) = write_unpacked_pack(&dest_dir, &unpacked.files) {
        let _ = fs::remove_dir_all(&dest_dir);
        return PackWorkerEvent {
            pack_id: spec.id.to_owned(),
            status: PdkPackStatus::Error(err.clone()),
            extra_dirs: Vec::new(),
            toast_error: Some(err),
        };
    }

    PackWorkerEvent {
        pack_id: spec.id.to_owned(),
        status: PdkPackStatus::Installed {
            symbol_count: unpacked.symbol_count,
            model_count: unpacked.model_count,
            source: "downloaded pack".to_owned(),
        },
        extra_dirs: vec![dest_dir],
        toast_error: None,
    }
}

fn fetch_pack_bytes(url: &str, progress: &dyn Fn(u64, u64)) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") && !url.starts_with("http://127.0.0.1") {
        return Err(format!("refused non-HTTPS PDK pack URL `{url}`"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(lunarschem_https::tls_config())
        .http_status_as_error(false)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(TOTAL_TIMEOUT))
        .max_redirects(MAX_REDIRECTS)
        .user_agent("LunarSchem PDK pack installer")
        .build()
        .into();

    let response = agent
        .get(url)
        .call()
        .map_err(|e| format!("could not download PDK pack from {url}: {e}"))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!(
            "PDK pack download failed (HTTP {status} from {url})"
        ));
    }
    let body = response.into_body();
    let total = body.content_length().unwrap_or(0);
    let mut reader = body
        .into_reader()
        .take(MAX_PACK_ZIP_BYTES.saturating_add(1));
    let mut bytes = Vec::new();
    let mut reported = Instant::now();
    loop {
        let read = reader
            .by_ref()
            .take(64 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("PDK pack transfer interrupted: {e}"))?;
        if read == 0 {
            break;
        }
        if reported.elapsed() >= REPORT_EVERY {
            reported = Instant::now();
            progress(bytes.len() as u64, total);
        }
    }
    progress(bytes.len() as u64, total);
    if bytes.len() as u64 > MAX_PACK_ZIP_BYTES {
        return Err("PDK pack download exceeded 32 MiB limit".to_owned());
    }
    Ok(bytes)
}

fn write_unpacked_pack(dest_dir: &Path, files: &[(String, String)]) -> Result<(), String> {
    if dest_dir.exists() {
        fs::remove_dir_all(dest_dir).map_err(|e| {
            format!(
                "failed clearing old PDK pack dir {}: {e}",
                dest_dir.display()
            )
        })?;
    }
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("failed creating PDK pack dir {}: {e}", dest_dir.display()))?;
    for (rel, text) in files {
        let mut target = dest_dir.to_path_buf();
        for comp in Path::new(rel).components() {
            match comp {
                std::path::Component::Normal(seg) => target.push(seg),
                _ => return Err(format!("refused unsafe PDK path `{rel}`")),
            }
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed creating parent dir {}: {e}", parent.display()))?;
        }
        fs::write(&target, text.as_bytes())
            .map_err(|e| format!("failed writing {}: {e}", target.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Write as _;
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn a_download_reports_what_came_and_how_much_there_is() -> Result<(), Box<dyn std::error::Error>>
    {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!(
            "http://127.0.0.1:{}/pack.zip",
            listener.local_addr()?.port()
        );
        let server = thread::spawn(move || -> std::io::Result<()> {
            let (mut stream, _) = listener.accept()?;
            let _ = stream.read(&mut [0u8; 2048])?;
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 300000\r\n\r\n")?;
            for _ in 0..3 {
                stream.write_all(&[7u8; 100_000])?;
                stream.flush()?;
                thread::sleep(REPORT_EVERY + Duration::from_millis(50));
            }
            Ok(())
        });
        let seen = RefCell::new(Vec::new());
        let bytes = fetch_pack_bytes(&url, &|received, total| {
            seen.borrow_mut().push((received, total));
        })?;
        server.join().map_err(|_| "server failed")??;
        assert_eq!(bytes.len(), 300_000);
        let seen = seen.into_inner();
        assert!(seen.len() >= 2, "{seen:?}");
        assert!(seen.is_sorted() && seen.iter().all(|(_, total)| *total == 300_000));
        assert_eq!(seen.last(), Some(&(300_000, 300_000)));
        Ok(())
    }
}
