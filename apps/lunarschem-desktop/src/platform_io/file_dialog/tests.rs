// SPDX-License-Identifier: GPL-3.0-or-later
use std::time::{Duration, Instant};

use super::*;

/// Runs `dialog` on a thread of its own, as the app does, and answers its questions one after the
/// other. Gives what it came to and the questions asked.
fn answered(
    dialog: impl FnOnce(Arc<Asker>) -> Option<PathBuf> + Send + 'static,
    answers: &[Option<String>],
) -> Result<(Option<PathBuf>, Vec<PathQuestion>), String> {
    let asker = Arc::new(Asker::default());
    let for_thread = Arc::clone(&asker);
    let thread = std::thread::spawn(move || dialog(for_thread));
    let mut asked = Vec::new();
    for answer in answers {
        let start = Instant::now();
        let (question, reply) = loop {
            if let Some(new) = asker.state().new.take() {
                break new;
            }
            if start.elapsed() > Duration::from_secs(10) {
                return Err(format!("no question after {asked:?}"));
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        asked.push(question);
        reply.send(answer.clone()).map_err(|e| e.to_string())?;
    }
    let picked = thread.join().map_err(|_| "the dialog panicked")?;
    Ok((picked, asked))
}

fn typed(path: &Path) -> Option<String> {
    Some(path.display().to_string())
}

#[test]
fn a_typed_path_can_be_whole_relative_or_in_the_home_folder() {
    let folder = Path::new("/w/designs");
    let path = |typed: &str| typed_path(typed, folder, Some(Path::new("/home/me")));
    for (typed, expected) in [
        ("amp.lsch", "/w/designs/amp.lsch"),
        ("  /tmp/amp.lsch ", "/tmp/amp.lsch"),
        ("~/amp.lsch", "/home/me/amp.lsch"),
        ("~", "/home/me/"),
        ("~amp.lsch", "/w/designs/~amp.lsch"),
    ] {
        assert_eq!(path(typed), Some(PathBuf::from(expected)), "{typed}");
    }
    assert_eq!(path("  "), None);
}

#[test]
fn opening_asks_again_until_the_file_is_there() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = dir.path().join("amp.lsch");
    std::fs::write(&file, "").map_err(|e| e.to_string())?;
    let folder = dir.path().to_path_buf();
    let (picked, asked) = answered(
        move |asker| {
            FileDialog::new(&asker, "Open File")
                .folder(Some(&folder))
                .typed(Wanted::File, "")
        },
        &[
            typed(dir.path()),
            typed(&dir.path().join("other.lsch")),
            Some(String::new()),
            typed(&file),
        ],
    )?;
    assert_eq!(picked, Some(file));
    let start = asked[0].path.as_deref().unwrap_or_default();
    assert_eq!(start, dir.path().join("").display().to_string());
    assert!(asked[0].note.contains("zenity"), "{:?}", asked[0]);
    let errors: Vec<_> = asked.iter().map(|q| q.error.as_deref()).collect();
    assert!(errors[0].is_none());
    assert!(errors[1].is_some_and(|e| e.ends_with("is a folder")));
    assert!(errors[2].is_some_and(|e| e.ends_with("other.lsch is not there")));
    assert_eq!(errors[3], Some("Type a path"));
    Ok(())
}

/// Cancel gives nothing, and a file is replaced only on a yes.
#[test]
fn a_typed_save_never_replaces_a_file_unasked() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let taken = dir.path().join("amp.lsch");
    std::fs::write(&taken, "kept").map_err(|e| e.to_string())?;
    let free = dir.path().join("amp2.lsch");
    let folder = dir.path().to_path_buf();
    let save = move |asker: Arc<Asker>| {
        FileDialog::new(&asker, "Save As")
            .folder(Some(&folder))
            .typed_to_save("amp.lsch")
    };
    let missing = dir.path().join("no-such-folder").join("amp.lsch");
    let (picked, asked) = answered(save.clone(), &[typed(&missing), typed(&free)])?;
    assert_eq!(picked, Some(free));
    assert!(
        asked[1]
            .error
            .as_deref()
            .is_some_and(|e| e.contains("no-such-folder is not there"))
    );
    assert_eq!(
        asked[0].path,
        typed(&taken),
        "the suggested name in the folder"
    );
    assert_eq!(answered(save.clone(), &[None])?.0, None);
    // A No leads back to the path, and Cancel there gives nothing.
    let (picked, asked) = answered(save.clone(), &[typed(&taken), None, None])?;
    assert_eq!(picked, None);
    assert_eq!(asked[1].path, None);
    assert_eq!(asked[1].note, "\"amp.lsch\" is there already. Replace it?");
    let yes = Some(String::new());
    assert_eq!(answered(save, &[typed(&taken), yes])?.0, Some(taken));
    Ok(())
}
