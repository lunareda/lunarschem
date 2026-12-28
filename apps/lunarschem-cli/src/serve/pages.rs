// SPDX-License-Identifier: GPL-3.0-or-later
//! The files of the web app, as `cargo xtask web` stages them. Its page gets one script more, which
//! asks for the key and tells the app that its files are on this computer.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use flate2::Compression;
use flate2::read::GzEncoder;

use crate::simulate::http::{ParsedHttpRequest, write_json_response};

const START_SCRIPT: &str = include_str!("start.js");
const START_PATH: &str = "/serve/start.js";
const WEB_DIR_ENV: &str = "LUNARSCHEM_WEB_DIR";
/// Shorter answers are not worth packing.
const MIN_PACKED_BYTES: usize = 1024;
/// The engine, most of the download.
const ENGINE: &str = "pkg/lunarschem_web_bg.wasm";
/// Brotli's effort, of 11: higher takes many times as long for a few percent.
const ENGINE_BROTLI_QUALITY: i32 = 9;

/// A packed file and the state of the file it was made from.
type Packed = (String, Arc<Vec<u8>>);

pub(crate) struct Pages {
    dir: PathBuf,
    packed: Mutex<BTreeMap<PathBuf, Packed>>,
    /// The engine packed with Brotli, once [`Pages::pack_engine`] is done.
    engine: OnceLock<Packed>,
}

impl Pages {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            packed: Mutex::new(BTreeMap::new()),
            engine: OnceLock::new(),
        }
    }

    /// The web app in `given`, or the one installed with this program.
    pub(crate) fn find(given: Option<PathBuf>) -> Result<Self, String> {
        let has_app = |dir: &Path| dir.join("index.html").is_file() && dir.join("pkg").is_dir();
        let given = given.or_else(|| std::env::var_os(WEB_DIR_ENV).map(PathBuf::from));
        if let Some(dir) = given {
            return if has_app(&dir) {
                Ok(Self::new(dir))
            } else {
                Err(format!("{} does not hold the web app", dir.display()))
            };
        }
        lunarschem_toolpaths::bundled_dir("web")
            .filter(|dir| has_app(dir))
            .map(Self::new)
            .ok_or_else(|| {
                "the web app is not installed with this program. Install LunarSchem with its \
                 installer, or name the unpacked web app with --web-dir"
                    .to_owned()
            })
    }

    /// Pack the engine a quarter smaller than gzip does. It takes some seconds, so it is done beside
    /// the server; until then, and when it fails, browsers get gzip.
    pub(crate) fn pack_engine(&self) {
        let path = self.dir.join(ENGINE);
        let packed = file_tag(&path).and_then(|tag| {
            let bytes = brotli_packed(&fs::read(&path)?)?;
            Ok((tag, Arc::new(bytes)))
        });
        if let Ok(packed) = packed {
            let _ = self.engine.set(packed);
        }
    }

    /// Whether `req` asks for a file of the app, which holds nothing private.
    pub(crate) fn is_page(req: &ParsedHttpRequest) -> bool {
        matches!(req.method.as_str(), "GET" | "HEAD")
            && !req.path.starts_with("/v1/")
            && req.path != "/health"
    }

    pub(crate) fn answer(&self, stream: &mut TcpStream, req: &ParsedHttpRequest) -> io::Result<()> {
        if req.path == START_PATH {
            return write_page(stream, req, "text/javascript", START_SCRIPT.as_bytes());
        }
        let name = match req.path.trim_start_matches('/') {
            "" => "index.html",
            name => name,
        };
        // The service worker keeps an app that needs no computer behind it; this one does.
        let Some(path) = self.file(name).filter(|_| name != "sw.js") else {
            let body = serde_json::json!({ "error": "no such file" });
            return write_json_response(stream, 404, "Not Found", None, &body);
        };
        if name == "index.html" {
            let page = fs::read_to_string(&path)?;
            let script = format!("<script src=\".{START_PATH}\"></script>\n  </head>");
            let page = page.replacen("</head>", &script, 1);
            return write_page(stream, req, "text/html; charset=utf-8", page.as_bytes());
        }
        self.answer_file(stream, req, &path)
    }

    /// The file `name` of the app, never one outside its folder.
    fn file(&self, name: &str) -> Option<PathBuf> {
        let rel = Path::new(name);
        let inside = rel.components().all(|c| matches!(c, Component::Normal(_)));
        let path = self.dir.join(rel);
        (inside && !name.contains('\\') && path.is_file()).then_some(path)
    }

    fn answer_file(
        &self,
        stream: &mut TcpStream,
        req: &ParsedHttpRequest,
        path: &Path,
    ) -> io::Result<()> {
        let tag = file_tag(path)?;
        let kind = content_type(path);
        let mut head = format!(
            "Content-Type: {kind}\r\nCache-Control: no-cache\r\nETag: {tag}\r\nVary: Accept-Encoding\r\n"
        );
        if req.if_none_match.as_deref() == Some(tag.as_str()) {
            return write_raw(stream, req, (304, "Not Modified"), &head, &[]);
        }
        // Only the packed copy of this very file: it may have been replaced since.
        let engine = self.engine.get().filter(|(of, _)| *of == tag);
        if let Some((_, bytes)) = engine
            && req.accepts_brotli
            && path == self.dir.join(ENGINE)
        {
            head.push_str("Content-Encoding: br\r\n");
            return write_raw(stream, req, (200, "OK"), &head, bytes);
        }
        let packs = req.accepts_gzip && !matches!(kind, "image/png" | "application/zip");
        if !packs {
            return write_raw(stream, req, (200, "OK"), &head, &fs::read(path)?);
        }
        head.push_str("Content-Encoding: gzip\r\n");
        // The lock is held while packing, so that a second browser waits instead of packing too.
        let bytes = match self.packed.lock() {
            Ok(mut packed) => match packed.get(path) {
                Some((of, bytes)) if *of == tag => Arc::clone(bytes),
                _ => {
                    let bytes = Arc::new(gzip(&fs::read(path)?, Compression::default())?);
                    packed.insert(path.to_path_buf(), (tag, Arc::clone(&bytes)));
                    bytes
                }
            },
            Err(_) => Arc::new(gzip(&fs::read(path)?, Compression::fast())?),
        };
        write_raw(stream, req, (200, "OK"), &head, &bytes)
    }
}

/// Names the state of a file, for browsers that have it already.
fn file_tag(path: &Path) -> io::Result<String> {
    let meta = fs::metadata(path)?;
    let changed = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    Ok(format!("\"{changed:x}-{:x}\"", meta.len()))
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn brotli_packed(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let params = brotli::enc::BrotliEncoderParams {
        quality: ENGINE_BROTLI_QUALITY,
        ..Default::default()
    };
    let mut out = Vec::new();
    brotli::BrotliCompress(&mut &bytes[..], &mut out, &params)?;
    Ok(out)
}

fn gzip(bytes: &[u8], level: Compression) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    GzEncoder::new(bytes, level).read_to_end(&mut out)?;
    Ok(out)
}

fn write_page(
    stream: &mut TcpStream,
    req: &ParsedHttpRequest,
    kind: &str,
    bytes: &[u8],
) -> io::Result<()> {
    let head = [("Content-Type", kind), ("Cache-Control", "no-cache")];
    write_bytes(stream, req, (200, "OK"), &head, bytes)
}

/// Answer with `bytes`, packed when the browser takes that.
pub(crate) fn write_bytes(
    stream: &mut TcpStream,
    req: &ParsedHttpRequest,
    status: (u16, &str),
    headers: &[(&str, &str)],
    bytes: &[u8],
) -> io::Result<()> {
    let mut head = String::new();
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if req.accepts_gzip && bytes.len() >= MIN_PACKED_BYTES {
        head.push_str("Content-Encoding: gzip\r\n");
        let packed = gzip(bytes, Compression::fast())?;
        return write_raw(stream, req, status, &head, &packed);
    }
    write_raw(stream, req, status, &head, bytes)
}

fn write_raw(
    stream: &mut TcpStream,
    req: &ParsedHttpRequest,
    (status, reason): (u16, &str),
    headers: &str,
    bytes: &[u8],
) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\
         X-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n\r\n",
        bytes.len()
    );
    stream.write_all(head.as_bytes())?;
    if req.method != "HEAD" {
        stream.write_all(bytes)?;
    }
    stream.flush()
}
