// SPDX-License-Identifier: GPL-3.0-or-later
//! The small part of XML that KLayout's files use: elements, text, entities and comments.
//!
//! Attributes are skipped. Entities are the five built-in ones and character numbers; a document
//! type that defines its own is rejected, which rules out files that expand without limit.

use crate::LayoutError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    Open(String),
    Close(String),
    Text(String),
}

pub(crate) struct XmlReader<'a> {
    format: &'static str,
    text: &'a str,
    at: usize,
    /// Set by `<a/>`, which is an opening and a closing at once.
    pending_close: Option<String>,
    open: Vec<String>,
}

const MAX_DEPTH: usize = 256;

impl<'a> XmlReader<'a> {
    pub const fn new(format: &'static str, text: &'a str) -> Self {
        Self {
            format,
            text,
            at: 0,
            pending_close: None,
            open: Vec::new(),
        }
    }

    pub fn error(&self, message: impl Into<String>) -> LayoutError {
        LayoutError::Malformed {
            format: self.format,
            offset: self.at,
            message: message.into(),
        }
    }

    fn rest(&self) -> &'a str {
        self.text.get(self.at..).unwrap_or("")
    }

    /// Move past `end` and return what came before it.
    fn take_until(&mut self, end: &str) -> Result<&'a str, LayoutError> {
        let rest = self.rest();
        let len = rest
            .find(end)
            .ok_or_else(|| self.error(format!("file ends before `{end}`")))?;
        self.at += len + end.len();
        Ok(rest.get(..len).unwrap_or(""))
    }

    /// The next event, or `None` at the end of a complete document.
    pub fn next(&mut self) -> Result<Option<Event>, LayoutError> {
        if let Some(name) = self.pending_close.take() {
            return Ok(Some(Event::Close(name)));
        }
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return match self.open.last() {
                    Some(name) => Err(self.error(format!("file ends inside <{name}>"))),
                    None => Ok(None),
                };
            }
            if rest.starts_with("<!--") {
                self.take_until("-->")?;
            } else if rest.starts_with("<?") {
                self.take_until("?>")?;
            } else if rest.starts_with("<![CDATA[") {
                self.at += "<![CDATA[".len();
                return Ok(Some(Event::Text(self.take_until("]]>")?.to_owned())));
            } else if rest.starts_with("<!") {
                return Err(self.error("document type declarations are not accepted"));
            } else if rest.starts_with('<') {
                self.at += 1;
                return self.tag().map(Some);
            } else {
                let len = rest.find('<').unwrap_or(rest.len());
                let raw = rest.get(..len).unwrap_or("");
                self.at += len;
                if !raw.trim().is_empty() {
                    return self.unescape(raw).map(|t| Some(Event::Text(t)));
                }
            }
        }
    }

    fn tag(&mut self) -> Result<Event, LayoutError> {
        let body = self.take_until(">")?;
        if let Some(name) = body.strip_prefix('/') {
            let name = name.trim();
            return match self.open.pop() {
                Some(open) if open == name => Ok(Event::Close(open)),
                _ => Err(self.error(format!("</{name}> closes nothing"))),
            };
        }
        let empty = body.ends_with('/');
        let name = body
            .trim_end_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_owned();
        if name.is_empty() {
            return Err(self.error("element without a name"));
        }
        if empty {
            self.pending_close = Some(name.clone());
        } else {
            if self.open.len() >= MAX_DEPTH {
                return Err(self.error("elements are nested too deeply"));
            }
            self.open.push(name.clone());
        }
        Ok(Event::Open(name))
    }

    fn unescape(&self, raw: &str) -> Result<String, LayoutError> {
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(i) = rest.find('&') {
            out.push_str(rest.get(..i).unwrap_or(""));
            let tail = rest.get(i + 1..).unwrap_or("");
            let end = tail
                .find(';')
                .ok_or_else(|| self.error("`&` without `;`"))?;
            let name = tail.get(..end).unwrap_or("");
            let c = match name {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => name
                    .strip_prefix("#x")
                    .map(|h| u32::from_str_radix(h, 16))
                    .or_else(|| name.strip_prefix('#').map(str::parse))
                    .and_then(Result::ok)
                    .and_then(char::from_u32),
            };
            out.push(c.ok_or_else(|| self.error(format!("unknown entity `&{name};`")))?);
            rest = tail.get(end + 1..).unwrap_or("");
        }
        out.push_str(rest);
        Ok(out)
    }
}
