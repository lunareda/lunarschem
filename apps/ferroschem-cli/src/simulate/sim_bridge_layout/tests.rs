// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::io::Read;
use std::net::TcpListener;

/// A connection: the bridge's end and the browser's.
fn pair() -> io::Result<(TcpStream, TcpStream)> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let browser = TcpStream::connect(listener.local_addr()?)?;
    Ok((listener.accept()?.0, browser))
}

#[test]
fn a_check_answers_in_the_body_and_a_closed_browser_is_noticed() -> io::Result<()> {
    let bridge = LayoutBridge { pdk_root: None };
    let (mut ours, mut browser) = pair()?;
    assert!(!gone(&ours));
    bridge.serve(&mut ours, b"not a check".to_vec())?;
    drop(ours);
    let mut text = String::new();
    browser.read_to_string(&mut text)?;
    let answer: Value = serde_json::from_str(&text)?;
    assert_eq!(answer["refused"]["kind"], json!("failed"), "{answer}");

    let (ours, browser) = pair()?;
    drop(browser);
    std::thread::sleep(Duration::from_millis(50));
    assert!(gone(&ours));
    Ok(())
}
