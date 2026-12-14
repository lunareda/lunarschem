// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for the desktop look-up of local AI tools, against a fake runner on a loopback port.

use std::io::Write;
use std::net::TcpListener;

use ferroschem_assistant::local::{LocalCatalog, RunnerStatus};

use super::{detect_with, expand_path};

/// A one-shot fake runner on a free loopback port that answers one request.
fn fake_runner(body: &'static str) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0_u8; 1024];
            let _ = std::io::Read::read(&mut stream, &mut buf);
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    Ok(port)
}

#[test]
fn finds_a_running_fake_runner_and_skips_a_silent_port() -> Result<(), Box<dyn std::error::Error>> {
    let port = fake_runner(r#"{"data":[{"id":"tiny"}]}"#)?;
    // A port that was free a moment ago: nothing listens there.
    let silent = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())?;
    let list = format!(
        "[[runner]]\nid = \"up\"\nname = \"Up\"\nport = {port}\napi_base = \"/v1\"\nmodels_path = \"/v1/models\"\nprograms = []\n\n\
         [[runner]]\nid = \"down\"\nname = \"Down\"\nport = {silent}\napi_base = \"/v1\"\nmodels_path = \"/v1/models\"\nprograms = []\n"
    );
    let catalog = LocalCatalog::parse(&list)?;
    let found = detect_with(&catalog, "linux");
    let status = |id: &str| {
        found
            .runners
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.status.clone())
    };
    assert_eq!(status("up"), Some(RunnerStatus::Ready));
    assert_eq!(status("down"), Some(RunnerStatus::NotFound));
    Ok(())
}

#[cfg(unix)]
#[test]
fn expands_home_and_variables_and_refuses_missing_parts() -> Result<(), Box<dyn std::error::Error>>
{
    let home = std::env::var("HOME")?;
    assert_eq!(
        expand_path("~/x/y"),
        Some(std::path::PathBuf::from(format!("{home}/x/y")))
    );
    assert_eq!(
        expand_path("{HOME}/z"),
        Some(std::path::PathBuf::from(format!("{home}/z")))
    );
    assert_eq!(expand_path("{FERROSCHEM_SURELY_UNSET_VAR}/z"), None);
    assert_eq!(expand_path("relative/path"), None);
    Ok(())
}
