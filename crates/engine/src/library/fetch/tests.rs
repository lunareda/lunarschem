// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::json;

use super::*;
use crate::HostRequest;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn addresses_outside_the_rules_are_refused() -> TestResult {
    let sources = parse_model_sources(&["models.example.org", "gitlab.com/kicad/"])?;
    let ok = check_model_url(
        "HTTPS://Files.Models.Example.org:443/a/op07.lib#top",
        &sources,
    )?;
    assert_eq!(ok.url, "https://Files.Models.Example.org:443/a/op07.lib");
    assert_eq!(ok.host, "files.models.example.org");
    assert!(check_model_url("https://gitlab.com/kicad/libs/x.lib", &sources).is_ok());
    // Every line of the built-in list is a usable site, so the list never comes out empty.
    assert_eq!(
        default_model_sources().len(),
        default_model_source_entries().len()
    );

    for (url, why) in [
        ("http://models.example.org/x.lib", "plain http"),
        ("ftp://models.example.org/x.lib", "other scheme"),
        ("https://user:pw@models.example.org/x.lib", "credentials"),
        ("https://models.example.org:8443/x.lib", "other port"),
        ("https://93.184.216.34/x.lib", "raw IPv4"),
        ("https://[::1]/x.lib", "raw IPv6"),
        ("https://models.example.org/a/../../etc/x", "path escape"),
        ("https://models.example.org/x y.lib", "space"),
        (
            "https://notmodels.example.org.evil.test/x.lib",
            "look-alike host",
        ),
        ("https://gitlab.com/other/x.lib", "outside the path prefix"),
    ] {
        assert!(check_model_url(url, &sources).is_err(), "{why}: {url}");
    }
    assert!(matches!(
        check_model_url("https://elsewhere.test/x.lib", &sources),
        Err(UrlRefusal::NotListed { .. })
    ));

    // Redirects are resolved and must pass the same check again.
    let hop = resolve_redirect(&ok, "/b/op07.lib").ok_or("relative redirect")?;
    assert!(check_model_url(&hop, &sources).is_ok());
    let away = resolve_redirect(&ok, "https://cdn.elsewhere.test/op07.lib").ok_or("absolute")?;
    assert!(check_model_url(&away, &sources).is_err());
    assert!(resolve_redirect(&ok, "//cdn.elsewhere.test/x").is_none());
    assert!(ModelSource::parse("localhost").is_err());
    Ok(())
}

#[test]
fn downloaded_files_are_sorted_by_content_not_name() {
    assert_eq!(
        sniff_download(b"* op amp\n.subckt OP07 1 2 3"),
        DownloadKind::Text
    );
    assert_eq!(sniff_download(b"PK\x03\x04rest"), DownloadKind::Zip);
    assert_eq!(
        sniff_download(b"\n  <!DOCTYPE html><html>sign in"),
        DownloadKind::WebPage
    );
    assert_eq!(
        sniff_download(b"\x7fELF\x02\x01\x00\x00"),
        DownloadKind::Binary
    );
    assert_eq!(DownloadKind::WebPage.size_limit(), None);
    assert_eq!(DownloadKind::Text.size_limit(), Some(MAX_MODEL_TEXT_BYTES));
    assert_eq!(
        download_file_name("/a/../.hidden op.lib", DownloadKind::Text),
        "hidden_op.lib"
    );
    assert_eq!(
        download_file_name("/get?id=3", DownloadKind::Zip),
        "get_id_3.zip"
    );
}

#[test]
fn a_download_waits_for_approval_and_shows_no_file_text() -> TestResult {
    let mut s = Session::new();
    s.execute(
        "model.sources.set",
        &json!({ "sources": ["models.example.org"] }),
    )?;
    assert!(!s.is_enabled("model.fetch.approve"));

    let asked = s.execute(
        "model.fetch.request",
        &json!({ "url": "https://models.example.org/op07.lib", "reason": "OP07 op amp" }),
    )?;
    assert_eq!(asked["status"], "awaiting_approval");
    let id = asked["id"].as_u64().ok_or("id")?;
    // Asking twice gives the same card.
    let again = s.execute(
        "model.fetch.request",
        &json!({ "url": "https://models.example.org/op07.lib" }),
    )?;
    assert_eq!(again["id"], json!(id));
    // Nothing reaches the host before the user says yes.
    assert!(s.take_host_requests().is_empty());
    assert!(s.start_model_download(id).is_none());
    assert!(s.model_downloads_pending(&[id]));

    s.execute("model.fetch.approve", &json!({ "id": id }))?;
    assert_eq!(s.take_host_requests(), vec![HostRequest::ModelFetch { id }]);
    let job = s.start_model_download(id).ok_or("job")?;
    assert_eq!(job.url, "https://models.example.org/op07.lib");
    let text = b"* OP07 macro model\n* All rights reserved.\n.SUBCKT OP07 1 2 3 4 5\nR1 1 2 1MEG\nE1 5 0 1 2 100k\n.ENDS OP07\n";
    let file = DownloadedModel {
        final_url: job.url,
        file_name: "op07.lib".into(),
        path: "/q/abc/op07.lib".into(),
        kind: DownloadKind::Text,
        bytes: 92,
        sha256: ferroschem_core::sha256_hex(text),
    };
    s.finish_model_download(id, Ok((file, text.to_vec())));
    assert!(!s.model_downloads_pending(&[id]));

    // The agent reads a check's summary, never the file.
    let status = s.execute("model.fetch.status", &json!({ "id": id }))?;
    assert_eq!(status["status"], "done");
    let checked = &status["summary"]["files"][0];
    assert_eq!(checked["entries"][0]["name"], "OP07");
    assert_eq!(checked["license"]["class"], "vendor_terms");
    assert!(!status.to_string().contains("1MEG"));

    // The model commands take the download in place of the file, and leave its text out.
    let inspect = s.execute("model.inspect", &json!({ "download": id }))?;
    assert_eq!(inspect["files"][0]["entries"][0]["pins"][4]["name"], "5");
    assert_eq!(checked["entries"][0]["pins"][4]["name"], "5");
    let converted = s.execute("model.convert", &json!({ "download": id }))?;
    assert!(converted.get("text").is_none());
    let bench = s.execute(
        "model.validate",
        &json!({ "download": id, "run": false, "roles": ["in_plus", "in_minus", "supply_pos", "supply_neg", "output"] }),
    )?;
    assert!(bench["bench"].get("deck").is_none());
    // An agent cannot point the model commands at files on disk.
    assert!(
        crate::assistant_param_refusal("model.inspect", &json!({ "path": "/etc/hosts" })).is_some()
    );
    assert!(crate::assistant_param_refusal("model.inspect", &json!({ "download": id })).is_none());

    // Bytes that do not match the hash the host recorded fail the download.
    let other = s.execute(
        "model.fetch.request",
        &json!({ "url": "https://models.example.org/b.lib" }),
    )?;
    let other = other["id"].as_u64().ok_or("id")?;
    s.execute("model.fetch.approve", &json!({ "id": other }))?;
    let job = s.start_model_download(other).ok_or("job")?;
    let file = DownloadedModel {
        final_url: job.url,
        file_name: "b.lib".into(),
        path: "/q/b.lib".into(),
        kind: DownloadKind::Text,
        bytes: 3,
        sha256: "0".repeat(64),
    };
    s.finish_model_download(other, Ok((file, b"* x".to_vec())));
    let status = s.execute("model.fetch.status", &json!({ "id": other }))?;
    assert_eq!(status["status"], "failed");
    assert!(s.model_download_content(other).is_none());
    Ok(())
}

#[test]
fn an_unlisted_site_needs_the_user_to_add_it() -> TestResult {
    let mut s = Session::new();
    s.execute("model.sources.set", &json!({ "sources": [] }))?;
    let asked = s.execute(
        "model.fetch.request",
        &json!({ "url": "https://parts.example.net/m/bc547.lib" }),
    )?;
    assert_eq!(asked["listed"], false);
    let id = asked["id"].as_u64().ok_or("id")?;
    assert!(
        s.execute("model.fetch.approve", &json!({ "id": id }))
            .is_err()
    );
    s.execute(
        "model.fetch.approve",
        &json!({ "id": id, "add_source": true }),
    )?;
    let sources = s.execute("model.sources.list", &json!({}))?;
    assert_eq!(sources["sources"], json!(["parts.example.net"]));

    // A refused request never reaches the host.
    let other = s.execute(
        "model.fetch.request",
        &json!({ "url": "https://parts.example.net/m/2n3904.lib" }),
    )?;
    let other_id = other["id"].as_u64().ok_or("id")?;
    s.execute("model.fetch.reject", &json!({ "id": other_id }))?;
    assert!(s.start_model_download(other_id).is_none());
    assert!(
        s.execute(
            "model.fetch.request",
            &json!({ "url": "http://parts.example.net/x" })
        )
        .is_err()
    );
    Ok(())
}
