// SPDX-License-Identifier: GPL-3.0-or-later
//! Making `lunarschem-cli` run from any terminal: a link to it in a folder on the `PATH`. The .msi
//! and .deb do this at install; a dragged .app and an unpacked archive cannot.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use lunarschem_ui_egui::{CommandLineLink, LunarSchemUi, Severity};

const NAME: &str = "lunarschem-cli";

type Outcome = Arc<Mutex<Option<Result<PathBuf, String>>>>;

/// Makes the link on a thread, as macOS may ask for the user's password.
#[derive(Default)]
pub(crate) struct CommandLineHost {
    outcome: Outcome,
}

impl CommandLineHost {
    pub(crate) fn link(&self) {
        let outcome = Arc::clone(&self.outcome);
        std::thread::spawn(move || {
            let made = program()
                .ok_or_else(|| "lunarschem-cli is not beside this app".to_owned())
                .and_then(|program| make_link(&program));
            if let Ok(mut outcome) = outcome.lock() {
                *outcome = Some(made);
            }
        });
    }

    pub(crate) fn pump(&self, ui: &mut LunarSchemUi) -> usize {
        let made = self.outcome.lock().ok().and_then(|mut o| o.take());
        let Some(made) = made else {
            return 0;
        };
        match made {
            Ok(link) => {
                ui.command_line = Some(CommandLineLink::Linked);
                // The PATH itself is the user's: it is never changed here.
                let on_path = link.parent().is_some_and(|dir| {
                    let path = std::env::var_os("PATH").unwrap_or_default();
                    std::env::split_paths(&path).any(|entry| entry == dir)
                });
                let then = if on_path || cfg!(target_os = "macos") {
                    "Open a new terminal to use it."
                } else {
                    "Its folder must be on your PATH to use it."
                };
                ui.toasts.push(
                    Severity::Success,
                    format!("Linked {}. {then}", link.display()),
                );
            }
            Err(why) => {
                ui.command_line = Some(CommandLineLink::Missing);
                ui.report_error(why);
            }
        }
        1
    }
}

/// The command line that came with this app, unless the installer already put it on the `PATH` or
/// it is somewhere that does not last.
fn program() -> Option<PathBuf> {
    if cfg!(windows) || std::env::var_os("APPIMAGE").is_some() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let program = lunarschem_files::real_path(exe).ok()?.with_file_name(NAME);
    (program.is_file() && !program.starts_with("/usr")).then_some(program)
}

/// Whether a terminal finds the command line; `None` when there is nothing to link.
pub(crate) fn state() -> Option<CommandLineLink> {
    let program = program()?;
    let found = lunarschem_toolpaths::find_program(NAME, &lunarschem_toolpaths::extra_dirs())
        .and_then(|path| lunarschem_files::real_path(path).ok());
    Some(if found.as_ref() == Some(&program) {
        CommandLineLink::Linked
    } else {
        CommandLineLink::Missing
    })
}

fn make_link(program: &Path) -> Result<PathBuf, String> {
    // macOS runs a downloaded app from a copy of its own until it is moved.
    if program
        .components()
        .any(|c| c.as_os_str() == "AppTranslocation")
    {
        return Err(
            "Move LunarSchem to the Applications folder and open it there first".to_owned(),
        );
    }
    let dir = if cfg!(target_os = "macos") {
        PathBuf::from("/usr/local/bin")
    } else {
        let home = std::env::var_os("HOME").ok_or("your home folder is not known")?;
        PathBuf::from(home).join(".local").join("bin")
    };
    let link = dir.join(NAME);
    if link.exists() {
        return match lunarschem_files::real_path(&link) {
            Ok(there) if there == program => Ok(link),
            _ => Err(taken(&link)),
        };
    }
    link_in(program, &link).or_else(|why| match why.kind() {
        std::io::ErrorKind::PermissionDenied if cfg!(target_os = "macos") => {
            link_as_administrator(program, &link)
        }
        std::io::ErrorKind::AlreadyExists => Err(taken(&link)),
        _ => Err(format!("cannot make {}: {why}", link.display())),
    })?;
    Ok(link)
}

fn taken(link: &Path) -> String {
    format!(
        "{} is there already and was left as it is. Remove it first to use this copy.",
        link.display()
    )
}

/// Makes the link where nothing is, or where a link leads nowhere, as after LunarSchem was moved.
/// Whatever else is there stays: the system refuses to make a link over it.
#[cfg(unix)]
fn link_in(program: &Path, link: &Path) -> std::io::Result<()> {
    if let Some(dir) = link.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if link.is_symlink() && !link.try_exists()? {
        std::fs::remove_file(link)?;
    }
    std::os::unix::fs::symlink(program, link)
}

#[cfg(not(unix))]
fn link_in(_program: &Path, _link: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// [`link_in`] for the shell, as `sh -c <this> sh <program> <link>`: also never over what is there.
const LINK_SCRIPT: &str = r#"set -e
mkdir -p "$(dirname "$2")"
if [ -L "$2" ] && [ ! -e "$2" ]; then rm "$2"; fi
if [ -e "$2" ]; then exit 1; fi
ln -s "$1" "$2""#;

/// macOS asks for the user's password in a window of its own.
fn link_as_administrator(program: &Path, link: &Path) -> Result<(), String> {
    let script = [
        "on run argv",
        "do shell script \"/bin/sh -c \" & quoted form of (item 1 of argv) & \" sh \" \
         & quoted form of (item 2 of argv) & \" \" & quoted form of (item 3 of argv) \
         with administrator privileges",
        "end run",
    ];
    let mut command = std::process::Command::new("osascript");
    for line in script {
        command.args(["-e", line]);
    }
    let answer = command
        .arg(LINK_SCRIPT)
        .args([program, link])
        .output()
        .map_err(|e| format!("cannot ask for the password: {e}"))?;
    if answer.status.success() {
        Ok(())
    } else {
        Err(format!(
            "The link was not made: {}",
            String::from_utf8_lossy(&answer.stderr).trim()
        ))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn by_shell(program: &Path, link: &Path) -> std::io::Result<()> {
        let status = std::process::Command::new("/bin/sh")
            .args(["-c", LINK_SCRIPT, "sh"])
            .args([program, link])
            .status()?;
        status
            .success()
            .then_some(())
            .ok_or_else(|| std::io::ErrorKind::AlreadyExists.into())
    }

    /// Both ways to link replace only a link that leads nowhere, never what the user has there.
    #[test]
    fn a_link_never_replaces_what_the_user_has() -> Result<(), std::io::Error> {
        let dir = std::env::temp_dir().join(format!("lunarschem link {}", std::process::id()));
        for (name, make) in [
            ("app", link_in as fn(&Path, &Path) -> std::io::Result<()>),
            ("shell", by_shell),
        ] {
            let bin = dir.join(name).join("bin");
            std::fs::create_dir_all(&bin)?;
            let (ours, theirs) = (dir.join(name).join("ours"), dir.join(name).join("theirs"));
            std::fs::write(&ours, "ours")?;
            std::fs::write(&theirs, "theirs")?;
            let link = bin.join(NAME);

            make(&ours, &link)?;
            assert_eq!(std::fs::read_link(&link)?, ours);
            // LunarSchem was moved: the old link leads nowhere.
            std::fs::remove_file(&link)?;
            std::os::unix::fs::symlink(dir.join("gone"), &link)?;
            make(&ours, &link)?;
            assert_eq!(std::fs::read_link(&link)?, ours);

            std::fs::remove_file(&link)?;
            std::os::unix::fs::symlink(&theirs, &link)?;
            assert!(make(&ours, &link).is_err());
            assert_eq!(std::fs::read_link(&link)?, theirs);

            std::fs::remove_file(&link)?;
            std::fs::write(&link, "a program")?;
            assert!(make(&ours, &link).is_err());
            assert_eq!(std::fs::read_to_string(&link)?, "a program");

            std::fs::remove_file(&link)?;
            std::fs::create_dir(&link)?;
            assert!(make(&ours, &link).is_err());
            assert_eq!(std::fs::read_dir(&link)?.count(), 0);
        }
        std::fs::remove_dir_all(&dir)
    }

    /// Without `Part`, the Windows installer would replace the whole PATH of the computer.
    #[test]
    fn the_windows_installer_adds_to_the_path_and_never_replaces_it() {
        let wxs = include_str!("../../windows/path.wxs");
        let entries: Vec<&str> = wxs.split("<Environment ").skip(1).collect();
        assert_eq!(entries.len(), 1);
        for needed in [
            r#"Part="last""#,
            r#"Action="set""#,
            r#"Value="[INSTALLDIR]""#,
        ] {
            assert!(
                entries.iter().all(|entry| entry.contains(needed)),
                "{needed}"
            );
        }
    }
}
