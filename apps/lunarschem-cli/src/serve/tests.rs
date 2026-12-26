// SPDX-License-Identifier: GPL-3.0-or-later
//! What `serve` lets a browser do, and what it refuses.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

const KEY: &str = "0123456789abcdef";

fn request(method: &str, path: &str, key: Option<&str>, origin: Option<&str>) -> ParsedHttpRequest {
    ParsedHttpRequest {
        method: method.to_owned(),
        path: path.to_owned(),
        host: Some("100.64.0.1:17411".to_owned()),
        origin: origin.map(str::to_owned),
        authorization: key.map(|key| format!("Bearer {key}")),
        ..ParsedHttpRequest::default()
    }
}

#[test]
fn only_the_pages_own_requests_with_the_key_are_answered() {
    let own = Some("http://100.64.0.1:17411");
    let api = "/v1/workspace/open";
    assert!(admit(&request("POST", api, Some(KEY), own), KEY).is_ok());
    // The app's own files hold nothing private, and the page asks for the key.
    assert!(admit(&request("GET", "/", None, None), KEY).is_ok());

    let status = |req: &ParsedHttpRequest| admit(req, KEY).map_err(|(status, ..)| status);
    assert_eq!(status(&request("POST", api, None, own)), Err(401));
    assert_eq!(status(&request("POST", api, Some("wrong"), own)), Err(401));
    // The health answer names folders of this computer.
    assert_eq!(status(&request("GET", "/health", None, None)), Err(401));
    let other = Some("http://evil.example:17411");
    assert_eq!(status(&request("POST", api, Some(KEY), other)), Err(403));
}

#[test]
fn the_address_and_a_short_key_are_checked() {
    let parse = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        parse_serve_args(&args)
    };
    let options = parse(&[
        "work",
        "--host",
        "100.64.0.1",
        "--port",
        "8080",
        "--token",
        KEY,
    ]);
    let options = options.ok().flatten();
    let found = options.map(|o| (o.folder, o.host.to_string(), o.port, o.token));
    let want = (
        PathBuf::from("work"),
        "100.64.0.1".to_owned(),
        8080,
        KEY.to_owned(),
    );
    assert_eq!(found, Some(want));
    assert!(parse(&["--token", "short"]).is_err());
    assert!(parse(&["--host", "my-pc"]).is_err());
}

fn served(root: &std::path::Path) -> Result<ServeState, String> {
    Ok(ServeState {
        root: lunarschem_files::real_path(root).map_err(|e| e.to_string())?,
        lib_dirs: Vec::new(),
        pages: Pages::new(root.to_path_buf()),
        bridge: BridgeState::new(SimBridgeConfig {
            port: 0,
            token: KEY.to_owned(),
            allowed_origins: Vec::new(),
            sandbox_include_dirs: Vec::new(),
            timeout_ms: 1_000,
            ngspice_bin: None,
            openvaf_bin: None,
            osdi_cache_dir: None,
            json_startup: false,
            pdk_dirs: Vec::new(),
            workspace: None,
            trust_hdl: false,
        })?,
        writing: Mutex::new(()),
        open: AtomicUsize::new(0),
    })
}

fn ask(state: &ServeState, op: &str, body: &Value) -> Result<Value, String> {
    workspace_api::answer(state, op, body.to_string().as_bytes())
}

#[test]
fn a_design_is_read_and_written_but_nothing_outside_the_folder() -> Result<(), String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let base = std::env::temp_dir().join(format!("lunarschem_serve_{nanos}"));
    let folder = base.join("work");
    let make = |path: PathBuf, text: &str| fs::write(path, text).map_err(|e| e.to_string());
    fs::create_dir_all(folder.join("designs")).map_err(|e| e.to_string())?;
    make(
        folder.join("lunarschem.toml"),
        "[libraries]\nsearch_paths = [\"designs\"]\n",
    )?;
    let pin = "v {xschem version=3.4.5 file_version=1.2}\nK {type=subcircuit}\nB 5 -2 -2 2 2 {name=A dir=in}\n";
    make(folder.join("designs/cell.sym"), pin)?;
    let inner = "v {xschem version=3.4.5 file_version=1.2}\n";
    make(folder.join("designs/cell.sch"), inner)?;
    let top = "v {xschem version=3.4.5 file_version=1.2}\nC {cell.sym} 0 0 0 0 {name=x1}\n";
    make(folder.join("designs/top.sch"), top)?;
    make(base.join("private.txt"), "private")?;

    let state = served(&folder)?;
    let root = ask(&state, "open", &json!({}))?["root"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let path = format!("{root}/designs/top.sch");
    let design = ask(&state, "design", &json!({ "path": path }))?;
    assert_eq!(design["text"], top);
    assert_eq!(design["symbols"][0]["name"], "cell.sym");
    assert_eq!(
        design["sheets"][0]["path"],
        format!("{root}/designs/cell.sch")
    );

    // Another program changes the file: a save says so and writes nothing.
    make(folder.join("designs/top.sch"), "changed outside")?;
    let mut save = json!({ "files": [{ "path": path, "text": "mine", "known": design["stamp"] }] });
    let answer = ask(&state, "write", &save)?;
    assert_eq!(answer["changed"][0]["path"], path);
    let on_disk = || fs::read_to_string(folder.join("designs/top.sch")).unwrap_or_default();
    assert_eq!(on_disk(), "changed outside");
    save["replace"] = json!(true);
    ask(&state, "write", &save)?;
    assert_eq!(on_disk(), "mine");

    for outside in [
        format!("{root}/../private.txt"),
        shown_path(&base.join("private.txt")),
        "/etc/hosts".to_owned(),
    ] {
        assert!(ask(&state, "file", &json!({ "path": outside })).is_err());
        let files = json!({ "files": [{ "path": outside, "text": "x" }], "replace": true });
        assert!(ask(&state, "write", &files).is_err());
    }
    assert!(
        ask(
            &state,
            "delete",
            &json!({ "path": "../private.txt", "is_dir": false })
        )
        .is_err()
    );
    assert!(base.join("private.txt").is_file());
    let _ = fs::remove_dir_all(&base);
    Ok(())
}

fn shown_path(path: &std::path::Path) -> String {
    workspace_api::shown(path)
}

/// The body `pages` answers with for the engine, and its `Content-Encoding`.
fn engine_answer(pages: &Pages, accepts: &str) -> Result<(Vec<u8>, String), std::io::Error> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let mut browser = TcpStream::connect(listener.local_addr()?)?;
    let (mut stream, _) = listener.accept()?;
    let asked =
        format!("GET /pkg/lunarschem_web_bg.wasm HTTP/1.1\r\nAccept-Encoding: {accepts}\r\n\r\n");
    browser.write_all(asked.as_bytes())?;
    let answer = std::thread::spawn(move || {
        let mut answer = Vec::new();
        browser.read_to_end(&mut answer).map(|_| answer)
    });
    let request = crate::simulate::http::read_http_request(&stream, |_| Ok(()));
    let request = request.map_err(|_| std::io::ErrorKind::InvalidData)?;
    pages.answer(&mut stream, &request)?;
    drop(stream);
    let answer = answer.join().map_err(|_| std::io::ErrorKind::Other)??;
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n");
    let split = split.ok_or(std::io::ErrorKind::InvalidData)?;
    let head = String::from_utf8_lossy(&answer[..split]).into_owned();
    let coding = head
        .lines()
        .find_map(|line| line.strip_prefix("Content-Encoding: "));
    let packed = &answer[split + 4..];
    let mut body = Vec::new();
    match coding {
        Some("br") => brotli::Decompressor::new(packed, 4096).read_to_end(&mut body)?,
        Some("gzip") => flate2::read::GzDecoder::new(packed).read_to_end(&mut body)?,
        _ => {
            body.extend_from_slice(packed);
            body.len()
        }
    };
    Ok((body, coding.unwrap_or("none").to_owned()))
}

/// However the engine is packed, the browser gets the file that is there now.
#[test]
fn the_engine_arrives_whole_in_every_packing() -> Result<(), std::io::Error> {
    let dir = std::env::temp_dir().join(format!("lunarschem_pages_{}", std::process::id()));
    fs::create_dir_all(dir.join("pkg"))?;
    let engine = dir.join("pkg/lunarschem_web_bg.wasm");
    let old: Vec<u8> = (0..300_000_u32)
        .map(|n| (n.wrapping_mul(n) / 7) as u8)
        .collect();
    fs::write(&engine, &old)?;
    let pages = Pages::new(dir.clone());
    let all = "gzip, deflate, br";
    let is = |body: &[u8], coding: &str| (body.to_vec(), coding.to_owned());

    assert_eq!(engine_answer(&pages, all)?, is(&old, "gzip"));
    pages.pack_engine();
    assert_eq!(engine_answer(&pages, all)?, is(&old, "br"));
    assert_eq!(engine_answer(&pages, "gzip, br;q=0")?, is(&old, "gzip"));
    assert_eq!(engine_answer(&pages, "identity")?, is(&old, "none"));

    // An update replaces the file while `serve` runs.
    fs::write(&engine, b"new engine")?;
    assert_eq!(engine_answer(&pages, all)?, is(b"new engine", "gzip"));
    fs::remove_dir_all(&dir)
}
