// SPDX-License-Identifier: GPL-3.0-or-later
//! Which addresses a model download may use, and what a downloaded file may be.
//!
//! Everything here is pure and `wasm32`-clean, so the engine, the desktop
//! downloader and the web bridge all apply the same rules:
//! - only `https`, on the default port, with no user name or password in the
//!   address and no raw IP address;
//! - only sites on the user's source list (a host, or a host and a path prefix);
//! - a downloaded file must be text or a zip archive, never a web page or a
//!   program, and never larger than the limits below.

use std::fmt;

/// Largest model text file a download may return.
pub const MAX_MODEL_TEXT_BYTES: u64 = 5 * 1024 * 1024;
/// Largest zip archive a download may return (what is inside is checked on import).
pub const MAX_MODEL_ARCHIVE_BYTES: u64 = 20 * 1024 * 1024;
/// Most redirects one download follows; each one is checked like the first address.
pub const MAX_MODEL_REDIRECTS: usize = 5;
/// Longest address accepted.
pub const MAX_MODEL_URL_LEN: usize = 2048;
/// Most entries on the source list.
pub const MAX_MODEL_SOURCES: usize = 200;

/// The built-in source list file: open-source projects and the sites of a few
/// component makers, one entry per line, `#` starting a comment.
const BUILT_IN_MODEL_SOURCES: &str = include_str!("../../../assets/model-sources.txt");

/// Entries a new installation starts with, read from the built-in list file.
#[must_use]
pub fn default_model_source_entries() -> Vec<&'static str> {
    BUILT_IN_MODEL_SOURCES
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// One entry on the source list: a host, with an optional path prefix.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ModelSource {
    /// Lower-case host name; its subdomains match too.
    pub host: String,
    /// Path the address must start with, such as `/kicad/`; empty for any path.
    pub path_prefix: String,
}

impl ModelSource {
    /// Read an entry written as `host` or `host/path/prefix`. A leading
    /// `https://` is accepted and dropped.
    ///
    /// # Errors
    /// Returns a sentence saying what is wrong with the entry.
    pub fn parse(entry: &str) -> Result<Self, String> {
        let trimmed = entry.trim();
        let rest = strip_prefix_ignore_case(trimmed, "https://").unwrap_or(trimmed);
        if rest.is_empty() {
            return Err("a source cannot be empty".to_owned());
        }
        if rest.len() > MAX_MODEL_URL_LEN || rest.chars().any(|c| c.is_control() || c == ' ') {
            return Err(format!("`{trimmed}` is not a site name"));
        }
        let (host, path) = match rest.find('/') {
            Some(i) => rest.split_at(i),
            None => (rest, ""),
        };
        let host = host.to_ascii_lowercase();
        check_host(&host).map_err(|why| format!("`{trimmed}`: {why}"))?;
        if path.contains(['?', '#', '\\']) || path.split('/').any(|seg| seg == "..") {
            return Err(format!(
                "`{trimmed}`: the path part must be a plain folder path"
            ));
        }
        Ok(Self {
            host,
            path_prefix: path.to_owned(),
        })
    }

    /// True when `host` and `path` fall under this entry.
    #[must_use]
    pub fn covers(&self, host: &str, path: &str) -> bool {
        let host_ok = host == self.host
            || host
                .strip_suffix(self.host.as_str())
                .is_some_and(|head| head.ends_with('.'));
        host_ok && path.starts_with(self.path_prefix.as_str())
    }
}

impl fmt::Display for ModelSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.host, self.path_prefix)
    }
}

/// Read a whole source list, dropping duplicates and keeping the given order.
///
/// # Errors
/// Returns the first entry that is not a valid source, or a list that is too long.
pub fn parse_model_sources<S: AsRef<str>>(entries: &[S]) -> Result<Vec<ModelSource>, String> {
    if entries.len() > MAX_MODEL_SOURCES {
        return Err(format!("at most {MAX_MODEL_SOURCES} sources are allowed"));
    }
    let mut out: Vec<ModelSource> = Vec::with_capacity(entries.len());
    for entry in entries {
        let source = ModelSource::parse(entry.as_ref())?;
        if !out.contains(&source) {
            out.push(source);
        }
    }
    Ok(out)
}

/// The starting source list ([`default_model_source_entries`]).
#[must_use]
pub fn default_model_sources() -> Vec<ModelSource> {
    parse_model_sources(&default_model_source_entries()).unwrap_or_default()
}

/// An address that passed [`check_model_url`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedUrl {
    /// The address to request, with any `#fragment` removed.
    pub url: String,
    /// Lower-case host.
    pub host: String,
    /// Path, starting with `/`.
    pub path: String,
}

/// Why an address may not be downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlRefusal {
    /// Not `https`.
    NotHttps,
    /// Malformed, too long, or holding a name, password, port or raw IP address.
    Malformed(String),
    /// The site is not on the source list.
    NotListed { host: String },
}

impl fmt::Display for UrlRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotHttps => f.write_str("only https addresses can be downloaded"),
            Self::Malformed(why) => write!(f, "the address cannot be used: {why}"),
            Self::NotListed { host } => write!(
                f,
                "`{host}` is not on the list of model sources; the user can add it in Preferences > AI or on the download card"
            ),
        }
    }
}

impl std::error::Error for UrlRefusal {}

/// Check that `url` may be downloaded from one of `sources`.
///
/// # Errors
/// Returns why the address is refused.
pub fn check_model_url(url: &str, sources: &[ModelSource]) -> Result<CheckedUrl, UrlRefusal> {
    let url = url.trim();
    if url.len() > MAX_MODEL_URL_LEN {
        return Err(UrlRefusal::Malformed("it is too long".to_owned()));
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(UrlRefusal::Malformed(
            "it holds spaces or control characters".to_owned(),
        ));
    }
    let Some(rest) = strip_prefix_ignore_case(url, "https://") else {
        return Err(UrlRefusal::NotHttps);
    };
    let without_fragment = rest.split('#').next().unwrap_or_default();
    let authority_end = without_fragment
        .find(['/', '?'])
        .unwrap_or(without_fragment.len());
    let (authority, tail) = without_fragment.split_at(authority_end);
    if authority.contains('@') {
        return Err(UrlRefusal::Malformed(
            "it holds a user name or password".to_owned(),
        ));
    }
    let host = match authority.rsplit_once(':') {
        Some((host, "443")) => host,
        Some(_) => {
            return Err(UrlRefusal::Malformed(
                "only the standard https port is allowed".to_owned(),
            ));
        }
        None => authority,
    }
    .to_ascii_lowercase();
    check_host(&host).map_err(|why| UrlRefusal::Malformed(why.to_owned()))?;
    let path = match tail.split('?').next() {
        Some(p) if p.starts_with('/') => p.to_owned(),
        _ => "/".to_owned(),
    };
    if path.split('/').any(|seg| seg == ".." || seg == ".") || path.contains('\\') {
        return Err(UrlRefusal::Malformed(
            "the path steps out of its folder".to_owned(),
        ));
    }
    if !sources.iter().any(|s| s.covers(&host, &path)) {
        return Err(UrlRefusal::NotListed { host });
    }
    Ok(CheckedUrl {
        url: format!("https://{without_fragment}"),
        host,
        path,
    })
}

/// Resolve a redirect's `Location` against the address that sent it. Only
/// absolute `https` addresses and absolute paths (`/x`) are understood; the
/// result still has to pass [`check_model_url`].
#[must_use]
pub fn resolve_redirect(from: &CheckedUrl, location: &str) -> Option<String> {
    let location = location.trim();
    if strip_prefix_ignore_case(location, "https://").is_some() {
        Some(location.to_owned())
    } else if location.starts_with('/') && !location.starts_with("//") {
        Some(format!("https://{}{location}", from.host))
    } else {
        None
    }
}

/// What a downloaded file turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadKind {
    /// Plain text, such as a SPICE model.
    Text,
    /// A zip archive, unpacked and checked on import.
    Zip,
    /// A web page: usually a sign-in or terms page instead of the file.
    WebPage,
    /// Anything else, such as a program or a PDF.
    Binary,
}

impl DownloadKind {
    /// Short name used in command results.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Zip => "zip",
            Self::WebPage => "web_page",
            Self::Binary => "binary",
        }
    }

    /// Largest size this kind of file may have, or `None` when it is refused.
    #[must_use]
    pub const fn size_limit(self) -> Option<u64> {
        match self {
            Self::Text => Some(MAX_MODEL_TEXT_BYTES),
            Self::Zip => Some(MAX_MODEL_ARCHIVE_BYTES),
            Self::WebPage | Self::Binary => None,
        }
    }
}

/// Tell what a file is from its first bytes.
#[must_use]
pub fn sniff_download(head: &[u8]) -> DownloadKind {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return DownloadKind::Zip;
    }
    let sample = head.get(..head.len().min(4096)).unwrap_or(head);
    if sample.contains(&0) || std::str::from_utf8(sample).is_err() && !mostly_text(sample) {
        return DownloadKind::Binary;
    }
    let lower: String = String::from_utf8_lossy(sample)
        .trim_start_matches('\u{feff}')
        .trim_start()
        .chars()
        .take(64)
        .collect::<String>()
        .to_ascii_lowercase();
    if lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || lower.starts_with("<?xml")
    {
        return DownloadKind::WebPage;
    }
    DownloadKind::Text
}

/// A safe file name for a download, taken from the last part of its path.
#[must_use]
pub fn download_file_name(path: &str, kind: DownloadKind) -> String {
    let last = path.rsplit('/').find(|s| !s.is_empty()).unwrap_or_default();
    let mut name: String = last
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    while name.starts_with('.') {
        name.remove(0);
    }
    if name.is_empty() {
        name = "model".to_owned();
    }
    let wanted = if kind == DownloadKind::Zip {
        ".zip"
    } else {
        ""
    };
    if !wanted.is_empty() && !name.to_ascii_lowercase().ends_with(wanted) {
        name.push_str(wanted);
    }
    name
}

fn mostly_text(sample: &[u8]) -> bool {
    // Older model files are often Latin-1; accept them when nearly every byte prints.
    let printable = sample
        .iter()
        .filter(|b| b.is_ascii_graphic() || b.is_ascii_whitespace() || **b >= 0xa0)
        .count();
    printable.saturating_mul(100) >= sample.len().saturating_mul(98)
}

fn check_host(host: &str) -> Result<(), &'static str> {
    if host.is_empty() || host.len() > 253 {
        return Err("the site name is missing or too long");
    }
    if host.starts_with('[') || host.contains(':') {
        return Err("raw IP addresses are not allowed");
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return Err("the site name holds characters a site name cannot have");
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2
        || labels
            .iter()
            .any(|l| l.is_empty() || l.len() > 63 || l.starts_with('-') || l.ends_with('-'))
    {
        return Err("it is not a full site name");
    }
    if labels.iter().all(|l| l.bytes().all(|b| b.is_ascii_digit())) {
        return Err("raw IP addresses are not allowed");
    }
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return Err("addresses on this computer or network are not allowed");
    }
    Ok(())
}

fn strip_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| s.get(prefix.len()..))
        .flatten()
}
