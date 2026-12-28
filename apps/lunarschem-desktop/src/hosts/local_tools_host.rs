// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop half of finding local AI tools: probe each model runner's port on
//! `127.0.0.1` and look for program files, on a background thread.
//!
//! What to look for comes from [`LocalCatalog`] (the tool list in the
//! assistant crate). This file only checks that files exist, reads the model
//! folders of runners that keep them (see [`folders`]), and sends one or two
//! short `GET`s per runner. It never runs, starts or installs a program.
//!
//! A runner that asks for an API key is asked again with the key the user
//! saved for it in LunarSchem (its own keychain slot), and only on
//! `127.0.0.1`. The key is never logged or kept in the result.

use std::collections::BTreeMap;
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use lunarschem_assistant::SecretString;
use lunarschem_assistant::local::{
    AssistantSpec, DETAILS_PROBE_SUFFIX, FoundPaths, LOOPBACK_HOST, LocalCatalog, LocalDetection,
    ProbeAnswer, ProgramLookup, RunnerProbe,
};

use crate::hosts::env_probe::find_executable;

mod folders;

/// Keys the user saved for runners that ask for one, by runner id.
pub(crate) type RunnerKeys = BTreeMap<String, SecretString>;

/// A runner on this machine answers in well under this; anything slower is not one.
const PROBE_CONNECT_TIMEOUT: Duration = Duration::from_millis(400);
const PROBE_GLOBAL_TIMEOUT: Duration = Duration::from_millis(1500);
/// Model lists are small; a bigger answer is not a runner's.
const MAX_PROBE_BODY_BYTES: u64 = 1024 * 1024;

/// Look for every tool in the built-in list. Blocks for up to about
/// [`PROBE_GLOBAL_TIMEOUT`]; call it off the UI thread.
pub(crate) fn detect_local_tools(keys: &RunnerKeys) -> Result<LocalDetection, String> {
    let catalog = LocalCatalog::builtin().map_err(|e| e.to_string())?;
    Ok(detect_with(&catalog, env::consts::OS, keys))
}

/// [`detect_local_tools`] for a given list and operating system (tests use a made-up list).
pub(crate) fn detect_with(catalog: &LocalCatalog, os: &str, keys: &RunnerKeys) -> LocalDetection {
    let folders = folders::read_folders(&catalog.folder_lookups(os));
    let probes = catalog.runner_probes_at(os, &folders);
    let answers = probe_all(&probes, keys);
    let found: FoundPaths = catalog
        .program_lookups(os)
        .iter()
        .filter_map(|lookup| {
            find_program(lookup).map(|path| (lookup.key.clone(), path.display().to_string()))
        })
        .collect();
    catalog.assemble_with(os, &answers, &found, &folders)
}

/// Send every probe at once, so the slowest one sets the wait. A runner that
/// asks for a key is asked once more with the key saved for it, if any.
fn probe_all(probes: &[RunnerProbe], keys: &RunnerKeys) -> BTreeMap<String, ProbeAnswer> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(lunarschem_https::tls_config())
        .http_status_as_error(false)
        .timeout_connect(Some(PROBE_CONNECT_TIMEOUT))
        .timeout_global(Some(PROBE_GLOBAL_TIMEOUT))
        .max_redirects(0)
        .build()
        .into();
    thread::scope(|scope| {
        let handles: Vec<_> = probes
            .iter()
            .map(|probe| {
                let agent = agent.clone();
                let runner = probe
                    .runner_id
                    .strip_suffix(DETAILS_PROBE_SUFFIX)
                    .unwrap_or(&probe.runner_id);
                let key = keys.get(runner);
                (
                    probe.runner_id.clone(),
                    scope.spawn(move || {
                        let answer = probe_one(&agent, &probe.url, None);
                        match (&answer, key) {
                            (
                                ProbeAnswer::Answered {
                                    status: 401 | 403, ..
                                },
                                Some(key),
                            ) => probe_one(&agent, &probe.url, Some(key)),
                            _ => answer,
                        }
                    }),
                )
            })
            .collect();
        handles
            .into_iter()
            .map(|(id, handle)| (id, handle.join().unwrap_or(ProbeAnswer::NoAnswer)))
            .collect()
    })
}

fn probe_one(agent: &ureq::Agent, url: &str, key: Option<&SecretString>) -> ProbeAnswer {
    // The list only ever plans loopback addresses; refuse anything else outright.
    let loopback = format!("http://{LOOPBACK_HOST}:");
    if !url.starts_with(&loopback) {
        return ProbeAnswer::NoAnswer;
    }
    let mut request = agent.get(url);
    if let Some(key) = key.filter(|k| !k.is_blank()) {
        request = request.header("Authorization", format!("Bearer {}", key.expose().trim()));
    }
    let Ok(response) = request.call() else {
        return ProbeAnswer::NoAnswer;
    };
    let status = response.status().as_u16();
    let mut bytes = Vec::new();
    let read = response
        .into_body()
        .into_reader()
        .take(MAX_PROBE_BODY_BYTES)
        .read_to_end(&mut bytes);
    // A body that is cut short, unreadable or not text is simply not a model list.
    let body = match read {
        Ok(_) if (bytes.len() as u64) < MAX_PROBE_BODY_BYTES => {
            String::from_utf8(bytes).unwrap_or_default()
        }
        _ => String::new(),
    };
    ProbeAnswer::Answered { status, body }
}

/// The protocol program of coding assistant `spec`, if it is installed.
pub(crate) fn find_assistant_program(spec: &AssistantSpec) -> Option<PathBuf> {
    find_program(&ProgramLookup {
        key: spec.id.clone(),
        programs: vec![spec.program.clone()],
        paths: spec.install_paths.clone(),
    })
}

/// First match for `lookup`: a program on the `PATH`, then a fixed install path.
fn find_program(lookup: &ProgramLookup) -> Option<PathBuf> {
    lookup
        .programs
        .iter()
        .find_map(|name| find_on_path(name))
        .or_else(|| {
            lookup
                .paths
                .iter()
                .filter_map(|raw| expand_path(raw))
                .find(|path| path.exists())
        })
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    // Only bare names come from the list; never let one name a path.
    if name.is_empty() || name.contains(['/', '\\']) {
        return None;
    }
    if cfg!(windows) {
        ["exe", "cmd"]
            .iter()
            .find_map(|ext| find_executable(&format!("{name}.{ext}")))
    } else {
        find_executable(name)
    }
}

/// Expand `~/` to the home folder and `{NAME}` to environment variable `NAME`.
/// Returns `None` when a part is missing, so no half-expanded path is checked.
pub(crate) fn expand_path(raw: &str) -> Option<PathBuf> {
    let home = || env::var_os("HOME").or_else(|| env::var_os("USERPROFILE"));
    let mut out = String::new();
    let mut rest = raw;
    if let Some(tail) = rest.strip_prefix("~/") {
        out.push_str(home()?.to_str()?);
        out.push('/');
        rest = tail;
    }
    while let Some(start) = rest.find('{') {
        out.push_str(rest.get(..start)?);
        let after = rest.get(start + 1..)?;
        let end = after.find('}')?;
        let name = after.get(..end)?;
        out.push_str(env::var(name).ok()?.as_str());
        rest = after.get(end + 1..)?;
    }
    out.push_str(rest);
    let path = PathBuf::from(out);
    path.is_absolute()
        .then_some(path)
        .filter(|p| p != Path::new("/"))
}

#[cfg(test)]
mod tests;
