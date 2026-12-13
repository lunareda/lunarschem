// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading KLayout's LVS report (`.lvsdb`).
//!
//! The file is one tree of `TAG(...)` groups. `J(...)` holds the circuit found in the layout, `H(...)`
//! the schematic, and `Z(...)` pairs the two: `N(3 5 1)` says that net 3 of the layout is net 5 of the
//! schematic. The last word is the verdict: `1` equal, `W` equal but with other sizes, `0` and `X` not
//! equal, `S` not compared. A missing partner is written `()`.
//!
//! Most of the file is shapes, so the reader walks over the text once and never builds the whole tree.

use std::collections::{BTreeMap, BTreeSet};

use crate::VerifyError;

/// Groups inside groups. Real reports stay below ten.
const MAX_DEPTH: usize = 64;
/// Names, numbers and pairs kept over the whole file.
const MAX_ITEMS: usize = 20_000_000;

/// One word or bracket of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// A group starts; a bare `(` has an empty tag.
    Open(String),
    Word(String),
    Close,
}

/// A group whose contents we keep.
#[derive(Debug, Default)]
struct Node {
    tag: String,
    /// Plain words; a missing partner `()` is an empty one.
    words: Vec<String>,
    groups: Vec<Node>,
}

impl Node {
    fn word(&self, i: usize) -> &str {
        self.words.get(i).map_or("", String::as_str)
    }

    fn all<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Self> {
        self.groups.iter().filter(move |g| g.tag == tag)
    }

    /// The name in `I(name)`.
    fn name(&self) -> Option<&str> {
        self.all("I").map(|i| i.word(0)).find(|n| !n.is_empty())
    }
}

/// A device or a placed cell.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Part {
    pub class: String,
    pub name: Option<String>,
    pub parameters: Vec<(String, f64)>,
}

/// One cell on one side. Parts are found by the numbers the pairs use.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Circuit {
    pub nets: BTreeMap<u64, Option<String>>,
    pub pins: Vec<Option<String>>,
    pub devices: BTreeMap<u64, Part>,
    pub cells: BTreeMap<u64, Part>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PairStatus {
    Equal,
    /// Paired, but sizes differ or the choice was not the only one.
    Warning,
    Different,
    Skipped,
}

/// Two partners by number, or one without a partner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pair {
    pub layout: Option<u64>,
    pub schematic: Option<u64>,
    pub status: PairStatus,
}

/// What was found for one cell.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CircuitPair {
    pub layout: Option<String>,
    pub schematic: Option<String>,
    pub status: PairStatus,
    pub nets: Vec<Pair>,
    pub pins: Vec<Pair>,
    pub devices: Vec<Pair>,
    pub cells: Vec<Pair>,
    /// KLayout's error messages about this cell.
    pub errors: Vec<String>,
    /// Its guesses, such as two nets that may be shorted.
    pub hints: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LvsDb {
    pub layout: BTreeMap<String, Circuit>,
    pub schematic: BTreeMap<String, Circuit>,
    /// The device models of the schematic, in small letters.
    pub schematic_devices: BTreeSet<String>,
    pub pairs: Vec<CircuitPair>,
    /// Messages that belong to no cell: errors, then the rest.
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// Read a report.
///
/// # Errors
/// When this is not a complete report in KLayout's short form. A run that was stopped half way leaves
/// such a file, and it must not read as "everything is equal".
pub(crate) fn parse_lvsdb(text: &str) -> Result<LvsDb, VerifyError> {
    let Some(body) = text.strip_prefix("#%lvsdb-klayout") else {
        return Err(broken("it does not start like a KLayout LVS report"));
    };
    let mut reader = Reader {
        bytes: body.as_bytes(),
        at: 0,
        items: 0,
    };
    let mut db = LvsDb::default();
    let mut seen = [false; 3];
    while let Some(token) = reader.next()? {
        let tag = match token {
            Token::Open(tag) => tag,
            Token::Word(_) => continue,
            Token::Close => return Err(broken("a bracket closes that was never opened")),
        };
        match tag.as_str() {
            "J" | "H" => {
                let side = usize::from(tag == "H");
                if let Some(s) = seen.get_mut(side) {
                    *s = true;
                }
                let mut circuits = BTreeMap::new();
                reader.each_group(|r, tag| {
                    match tag {
                        "X" => {
                            let (name, circuit) = circuit(&r.node(tag, 0)?);
                            circuits.insert(name, circuit);
                        }
                        "K" if side == 1 => {
                            let model = r.node(tag, 0)?.word(0).to_ascii_lowercase();
                            db.schematic_devices.insert(model);
                        }
                        "H" => db.message(&r.node(tag, 0)?),
                        _ => r.skip()?,
                    }
                    Ok(())
                })?;
                if side == 0 {
                    db.layout = circuits;
                } else {
                    db.schematic = circuits;
                }
            }
            "Z" => {
                seen[2] = true;
                reader.each_group(|r, tag| {
                    match tag {
                        "X" => db.pairs.push(circuit_pair(&r.node(tag, 0)?)?),
                        "L" => {
                            for m in r.node(tag, 0)?.all("M") {
                                db.message(m);
                            }
                        }
                        _ => r.skip()?,
                    }
                    Ok(())
                })?;
            }
            _ => reader.skip()?,
        }
    }
    if seen != [true; 3] {
        return Err(broken("a part of it is missing"));
    }
    Ok(db)
}

fn broken(why: &str) -> VerifyError {
    VerifyError::Failed(format!("KLayout's LVS report is broken: {why}"))
}

impl LvsDb {
    fn message(&mut self, m: &Node) {
        let text = message_text(m);
        let list = if m.word(0) == "E" {
            &mut self.errors
        } else {
            &mut self.warnings
        };
        list.extend(Some(text).filter(|t| !t.is_empty()));
    }
}

/// The text in `M(E B('text'))`.
fn message_text(m: &Node) -> String {
    m.all("B").next().map_or("", |b| b.word(0)).to_owned()
}

fn part(node: &Node, class: &str) -> Part {
    Part {
        // The layout's `D$nfet$2` is the model `nfet`; the rest tells apart shapes of it.
        class: class
            .split('$')
            .find(|p| !p.is_empty() && *p != "D")
            .unwrap_or(class)
            .to_owned(),
        name: node.name().map(str::to_owned),
        parameters: node
            .all("E")
            .filter_map(|e| Some((e.word(0).to_owned(), e.word(1).parse().ok()?)))
            .collect(),
    }
}

fn circuit(node: &Node) -> (String, Circuit) {
    let mut c = Circuit::default();
    for g in &node.groups {
        let id = g.word(0).parse::<u64>().ok();
        match (g.tag.as_str(), id) {
            ("N", Some(id)) => {
                c.nets.insert(id, g.name().map(str::to_owned));
            }
            ("P", _) => c.pins.push(g.name().map(str::to_owned)),
            ("D", Some(id)) => {
                c.devices.insert(id, part(g, g.word(1)));
            }
            ("X", Some(id)) => {
                c.cells.insert(id, part(g, g.word(1)));
            }
            _ => {}
        }
    }
    (node.word(0).to_owned(), c)
}

fn status(word: &str) -> Result<PairStatus, VerifyError> {
    match word {
        "1" => Ok(PairStatus::Equal),
        "W" => Ok(PairStatus::Warning),
        "0" | "X" => Ok(PairStatus::Different),
        "S" => Ok(PairStatus::Skipped),
        other => Err(broken(&format!("`{other}` is not a known verdict"))),
    }
}

fn pair(node: &Node) -> Result<Pair, VerifyError> {
    let side = |i| match node.word(i) {
        "" => Ok(None),
        w => w
            .parse()
            .map(Some)
            .map_err(|_| broken(&format!("`{w}` is not a number"))),
    };
    Ok(Pair {
        layout: side(0)?,
        schematic: side(1)?,
        status: status(node.word(2))?,
    })
}

fn circuit_pair(node: &Node) -> Result<CircuitPair, VerifyError> {
    let side = |i| Some(node.word(i).to_owned()).filter(|n| !n.is_empty());
    let inner = |tag: &str| {
        node.all("Z")
            .flat_map(|z| z.groups.iter().filter(|g| g.tag == tag))
            .map(pair)
            .collect::<Result<Vec<_>, _>>()
    };
    let (errors, hints): (Vec<&Node>, Vec<&Node>) = node
        .all("L")
        .flat_map(|l| l.all("M"))
        .partition(|m| m.word(0) == "E");
    let mut errors: Vec<String> = errors.into_iter().map(message_text).collect();
    let why = message_text(node);
    if !why.is_empty() {
        errors.push(why);
    }
    Ok(CircuitPair {
        layout: side(0),
        schematic: side(1),
        status: status(node.word(2))?,
        nets: inner("N")?,
        pins: inner("P")?,
        devices: inner("D")?,
        cells: inner("X")?,
        errors,
        hints: hints.into_iter().map(message_text).collect(),
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    items: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn next(&mut self) -> Result<Option<Token>, VerifyError> {
        loop {
            match self.peek() {
                None => return Ok(None),
                Some(b) if b.is_ascii_whitespace() => self.at += 1,
                Some(b'#') => {
                    while self.peek().is_some_and(|b| b != b'\n') {
                        self.at += 1;
                    }
                }
                Some(b'(') => {
                    self.at += 1;
                    return Ok(Some(Token::Open(String::new())));
                }
                Some(b')') => {
                    self.at += 1;
                    return Ok(Some(Token::Close));
                }
                Some(quote @ (b'\'' | b'"')) => return self.quoted(quote).map(Some),
                Some(_) => break,
            }
        }
        let start = self.at;
        while self
            .peek()
            .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(b, b'(' | b')' | b'\'' | b'"'))
        {
            // A backslash keeps the next character in the word.
            self.at += if self.peek() == Some(b'\\') { 2 } else { 1 };
        }
        self.at = self.at.min(self.bytes.len());
        let word = self.bytes.get(start..self.at).unwrap_or_default();
        let word = unescape(word);
        if self.peek() == Some(b'(') {
            self.at += 1;
            return Ok(Some(Token::Open(word)));
        }
        Ok(Some(Token::Word(word)))
    }

    fn quoted(&mut self, quote: u8) -> Result<Token, VerifyError> {
        self.at += 1;
        let start = self.at;
        while let Some(b) = self.peek() {
            if b == quote {
                let word = unescape(self.bytes.get(start..self.at).unwrap_or_default());
                self.at += 1;
                return Ok(Token::Word(word));
            }
            self.at += if b == b'\\' { 2 } else { 1 };
        }
        Err(broken("it ends inside a name"))
    }

    /// Pass over the rest of a group.
    fn skip(&mut self) -> Result<(), VerifyError> {
        let mut depth = 1usize;
        while depth > 0 {
            match self.next()? {
                Some(Token::Open(_)) => depth += 1,
                Some(Token::Close) => depth -= 1,
                Some(Token::Word(_)) => {}
                None => return Err(broken("it ends too early")),
            }
        }
        Ok(())
    }

    /// Call `f` for every group inside the current one. `f` has to read that group to its end.
    fn each_group(
        &mut self,
        mut f: impl FnMut(&mut Self, &str) -> Result<(), VerifyError>,
    ) -> Result<(), VerifyError> {
        loop {
            match self.next()? {
                Some(Token::Open(tag)) => f(self, &tag)?,
                Some(Token::Word(_)) => {}
                Some(Token::Close) => return Ok(()),
                None => return Err(broken("it ends too early")),
            }
        }
    }

    /// Read the rest of a group, without the shapes in it.
    fn node(&mut self, tag: &str, depth: usize) -> Result<Node, VerifyError> {
        if depth > MAX_DEPTH {
            return Err(broken("its brackets are nested too deeply"));
        }
        let mut node = Node {
            tag: tag.to_owned(),
            ..Node::default()
        };
        loop {
            match self.next()? {
                Some(Token::Open(tag)) => match tag.as_str() {
                    // `()`, a partner that does not exist, or the corner of a shape.
                    "" => {
                        self.skip()?;
                        node.words.push(String::new());
                    }
                    "R" | "Q" | "Y" | "T" | "C" | "S" => self.skip()?,
                    _ => {
                        let child = self.node(&tag, depth + 1)?;
                        node.groups.push(child);
                    }
                },
                Some(Token::Word(w)) => node.words.push(w),
                Some(Token::Close) => return Ok(node),
                None => return Err(broken("it ends too early")),
            }
            self.items += 1;
            if self.items > MAX_ITEMS {
                return Err(VerifyError::LimitExceeded(
                    "KLayout's LVS report is too large".to_owned(),
                ));
            }
        }
    }
}

fn unescape(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    if !text.contains('\\') {
        return text.into_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next() {
                Some('n') => ' ',
                Some(other) => other,
                None => '\\',
            },
            c => c,
        });
    }
    out
}

#[cfg(test)]
mod tests;
