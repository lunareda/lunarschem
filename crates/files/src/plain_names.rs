// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies of files under names that a line of a circuit can hold.
//!
//! ngspice drops the quotes in a `.model` line, puts it into lower case and splits it at spaces. A
//! library in `C:\\Program Files` or in the folder of a user named "Ada Lovelace" is then not
//! found. A copy in the run's folder with a short name, given relative to that folder, always is.

use std::io;
use std::path::Path;

/// ngspice's Icarus library on Windows. Its helper `ivlng.vpi` loads it by this very name, so a copy
/// under another name leaves the block without a function: its outputs then stay at 0.
const LOADED_BY_NAME: &str = "ivlng.dll";

/// Whether ngspice finds `path` when a `.model` line names it.
#[must_use]
pub fn fits_model_line(path: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./\\:+~@".contains(c);
    path.chars().all(plain) && {
        let lower = path.to_ascii_lowercase();
        lower == path || Path::new(&lower).exists()
    }
}

/// Copies each of `files` that is a file into `dir` and gives back its path and the copy's name,
/// such as `./lunar_block0.so`. Names of libraries that the system finds by itself are left out.
///
/// # Errors
/// The error of the first copy that fails, or two different files that both need the name
/// `ivlng.dll`.
pub fn copy_plain<'a>(
    files: impl IntoIterator<Item = &'a String>,
    dir: &Path,
) -> io::Result<Vec<(String, String)>> {
    let mut copies: Vec<(String, String)> = Vec::new();
    for file in files {
        let path = Path::new(file);
        if !path.is_file() || copies.iter().any(|(old, _)| old == file) {
            continue;
        }
        let ending = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
            .unwrap_or_default();
        let by_name = path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(LOADED_BY_NAME));
        let name = if by_name {
            LOADED_BY_NAME.to_owned()
        } else {
            format!("lunar_block{}{ending}", copies.len())
        };
        let given = format!("./{name}");
        if let Some((other, _)) = copies.iter().find(|(_, copy)| *copy == given) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("one run can use only one {name}, but its blocks name {other} and {file}"),
            ));
        }
        std::fs::copy(path, dir.join(&name))?;
        copies.push((file.clone(), given));
    }
    Ok(copies)
}

/// `deck` with every quoted path of `copies` replaced by its copy.
#[must_use]
pub fn name_copies(deck: &str, copies: &[(String, String)]) -> String {
    copies.iter().fold(deck.to_owned(), |text, (old, new)| {
        text.replace(&format!("\"{old}\""), &format!("\"{new}\""))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_with_a_space_or_a_letter_ngspice_changes_does_not_fit() {
        assert!(fits_model_line("/usr/lib/ngspice/ivlng.so"));
        assert!(fits_model_line("c:\\spice64\\lib\\ngspice\\ivlng.dll"));
        assert!(!fits_model_line("C:\\Program Files\\LunarSchem\\ivlng.dll"));
        assert!(!fits_model_line("/home/jos\u{e9}/.cache/x.so"));
        assert!(!fits_model_line("/no/such/Folder/x.so"));
    }

    #[test]
    fn copies_get_short_names_in_the_deck() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("lunar plain {}", std::process::id()));
        std::fs::create_dir_all(dir.join("Program Files"))?;
        std::fs::create_dir_all(dir.join("run"))?;
        let library = dir.join("Program Files").join("IVLNG.DLL");
        std::fs::write(&library, "library")?;
        let helper = library.with_extension("vpi");
        std::fs::write(&helper, "helper")?;
        let library = library.to_string_lossy().into_owned();
        let helper = helper.to_string_lossy().into_owned();
        // Two blocks name the same library.
        let files = [
            library.clone(),
            "libvvp".to_owned(),
            helper.clone(),
            library.clone(),
        ];
        let copies = copy_plain(&files, &dir.join("run"))?;
        let deck =
            format!(".model b d_cosim simulation=\"{library}\" lib_args=[\"libvvp\" \"{helper}\"]");
        // The helper loads the library by its own name, so that name stays.
        assert_eq!(
            name_copies(&deck, &copies),
            ".model b d_cosim simulation=\"./ivlng.dll\" lib_args=[\"libvvp\" \"./lunar_block1.vpi\"]"
        );
        assert!(dir.join("run/ivlng.dll").is_file());
        // Another library of that name would take the first one's place.
        let other = dir.join("ivlng.dll");
        std::fs::write(&other, "other")?;
        let both = [library, other.to_string_lossy().into_owned()];
        assert!(copy_plain(&both, &dir.join("run")).is_err());
        std::fs::remove_dir_all(&dir)
    }
}
