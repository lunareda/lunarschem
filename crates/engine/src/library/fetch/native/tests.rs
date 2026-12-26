// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::collections::VecDeque;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use super::super::{
    DownloadKind, MAX_MODEL_REDIRECTS, MAX_MODEL_TEXT_BYTES, ModelDownloadJob, parse_model_sources,
};
use super::*;

/// Answers each request with the next canned reply and records the address.
struct Canned {
    replies: RefCell<VecDeque<Reply>>,
    asked: RefCell<Vec<String>>,
}

impl Canned {
    fn new(replies: Vec<Reply>) -> Self {
        Self {
            replies: RefCell::new(replies.into()),
            asked: RefCell::new(Vec::new()),
        }
    }
}

impl Fetcher for Canned {
    fn get(&self, url: &str, _limit: u64) -> Result<Reply, String> {
        self.asked.borrow_mut().push(url.to_owned());
        self.replies
            .borrow_mut()
            .pop_front()
            .ok_or_else(|| "no more replies".to_owned())
    }
}

fn job(url: &str) -> Result<ModelDownloadJob, String> {
    Ok(ModelDownloadJob {
        id: 1,
        url: url.to_owned(),
        sources: parse_model_sources(&["models.example.org"])?,
    })
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!(
        "lunarschem-model-fetch-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_model_file_lands_in_quarantine_by_hash() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("ok");
    let text = b"* small signal NPN\n.model Q1 NPN(IS=1e-14 BF=200)\n".to_vec();
    let fetcher = Canned::new(vec![
        Reply::Redirect("/files/q1.lib".to_owned()),
        Reply::Body {
            status: 200,
            bytes: text.clone(),
        },
    ]);
    let (saved, bytes) =
        download_model(&job("https://models.example.org/get/q1")?, &fetcher, &dir)?;
    assert_eq!(saved.kind, DownloadKind::Text);
    assert_eq!(saved.file_name, "q1.lib");
    assert_eq!(saved.final_url, "https://models.example.org/files/q1.lib");
    assert_eq!(fs::read(&saved.path)?, text);
    assert_eq!(bytes, text);
    assert!(Path::new(&saved.path).starts_with(dir.join(&saved.sha256)));
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn unsafe_answers_are_refused_and_nothing_is_saved() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("refused");
    let start = job("https://models.example.org/get/q1")?;

    // A redirect off the source list is never followed.
    let off_list = Canned::new(vec![Reply::Redirect(
        "https://cdn.elsewhere.test/q1.lib".into(),
    )]);
    let err = download_model(&start, &off_list, &dir)
        .err()
        .ok_or("followed")?;
    assert!(err.contains("cdn.elsewhere.test"), "{err}");
    assert_eq!(off_list.asked.borrow().len(), 1);

    // A sign-in page, a program and an oversized file are refused.
    let page = Canned::new(vec![Reply::Body {
        status: 200,
        bytes: b"<!doctype html><p>Sign in".to_vec(),
    }]);
    assert!(download_model(&start, &page, &dir).is_err());
    let program = Canned::new(vec![Reply::Body {
        status: 200,
        bytes: b"\x7fELF\x02\x01\x01\x00".to_vec(),
    }]);
    assert!(download_model(&start, &program, &dir).is_err());
    let mut big = b"* model\n".to_vec();
    big.resize(usize::try_from(MAX_MODEL_TEXT_BYTES)? + 1, b'*');
    let oversized = Canned::new(vec![Reply::Body {
        status: 200,
        bytes: big,
    }]);
    assert!(download_model(&start, &oversized, &dir).is_err());

    // Endless redirects stop.
    let looping = Canned::new(
        (0..=MAX_MODEL_REDIRECTS + 1)
            .map(|_| Reply::Redirect("/get/q1".to_owned()))
            .collect(),
    );
    assert!(download_model(&start, &looping, &dir).is_err());
    assert!(!dir.exists(), "a refused download left files behind");
    Ok(())
}
