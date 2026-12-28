// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::json;

use super::*;
use crate::is_assistant_allowed_command;

fn offer(version: &str) -> UpdateOffer {
    UpdateOffer {
        version: version.to_owned(),
        date: None,
        notes: "Fixes.".to_owned(),
        release_page: None,
        size: Some(100),
        finish: UpdateFinish::Restart,
        manual_reason: None,
    }
}

#[test]
fn without_an_update_host_a_check_says_why_and_agents_cannot_install() -> Result<(), EngineError> {
    let mut s = Session::new();
    let answer = s.execute("app.update.check", &json!({}))?;
    assert_eq!(answer["state"], "unsupported");
    assert_eq!(answer["current_version"], CURRENT_VERSION);
    assert!(s.app_updates().take_requests().is_empty());
    assert!(s.execute("app.update.install", &json!({})).is_err());

    for id in ["app.update.check", "app.update.status"] {
        assert!(is_assistant_allowed_command(id), "{id}");
    }
    for id in [
        "app.update.download",
        "app.update.cancel",
        "app.update.install",
        "app.update.skip",
        "app.update.auto_check",
    ] {
        assert!(!is_assistant_allowed_command(id), "{id}");
    }
    Ok(())
}

#[test]
fn an_update_goes_from_check_to_install_in_every_tab() -> Result<(), EngineError> {
    let updates = AppUpdates::default();
    updates.set_unsupported(None);
    let mut tab_a = Session::new();
    let mut tab_b = Session::new();
    tab_a.set_app_updates(updates.clone());
    tab_b.set_app_updates(updates.clone());

    tab_a.execute("app.update.check", &json!({}))?;
    assert_eq!(
        updates.take_requests(),
        vec![UpdateRequest::Check { manual: true }]
    );
    assert!(
        !tab_b.is_enabled("app.update.check"),
        "a check is under way"
    );
    updates.check_finished(Ok(CheckFound::Available(offer("0.2.0"))));

    // The other tab sees the offer and downloads it.
    assert!(tab_b.is_enabled("app.update.download"));
    tab_b.execute("app.update.download", &json!({}))?;
    assert_eq!(updates.take_requests(), vec![UpdateRequest::Download]);
    updates.set_progress(40, 100);
    let status = tab_a.execute("app.update.status", &json!({}))?;
    assert_eq!(status["state"], "downloading");
    assert_eq!(status["received"], 40);
    updates.download_finished(DownloadEnd::Ready);
    tab_a.execute("app.update.install", &json!({}))?;
    assert_eq!(updates.take_requests(), vec![UpdateRequest::Install]);
    assert!(matches!(updates.status(), UpdateStatus::Installing { .. }));
    // The user cancels quitting because of unsaved work: Restart Now works again.
    updates.install_finished(InstallEnd::Postponed);
    tab_b.execute("app.update.install", &json!({}))?;
    assert_eq!(updates.take_requests(), vec![UpdateRequest::Install]);

    // A skipped version is not offered by the automatic check, but is when asked.
    let updates = AppUpdates::default();
    updates.set_unsupported(None);
    tab_a.set_app_updates(updates.clone());
    updates.request_check(false);
    updates.check_finished(Ok(CheckFound::Available(offer("0.3.0"))));
    tab_a.execute("app.update.skip", &json!({}))?;
    assert_eq!(updates.skipped().as_deref(), Some("0.3.0"));
    updates.request_check(false);
    updates.check_finished(Ok(CheckFound::Available(offer("0.3.0"))));
    assert_eq!(updates.status(), UpdateStatus::Idle);
    updates.request_check(true);
    updates.check_finished(Ok(CheckFound::Available(offer("0.3.0"))));
    assert!(matches!(updates.status(), UpdateStatus::Available { .. }));
    // An automatic check that fails stays quiet.
    updates.dismiss();
    updates.request_check(false);
    updates.check_finished(Err("offline".to_owned()));
    assert_eq!(updates.status(), UpdateStatus::Idle);
    // Preferences > Updates still tells how each check ended.
    assert_eq!(updates.last_answer(), Some(Err("offline".to_owned())));
    updates.request_check(true);
    let latest = CURRENT_VERSION.to_owned();
    updates.check_finished(Ok(CheckFound::UpToDate { latest }));
    updates.dismiss();
    assert_eq!(updates.last_answer(), Some(Ok(None)));
    Ok(())
}
