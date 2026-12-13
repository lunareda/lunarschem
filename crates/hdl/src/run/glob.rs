// SPDX-License-Identifier: GPL-3.0-or-later
//! The file patterns of `[digital] sources`: `*` and `?` within one folder name, `**` for
//! any number of folders. Brace and bracket patterns are not read.

/// Most folder names in one pattern; `**` may appear at most four times.
const MAX_PATTERN_PARTS: usize = 32;

/// True when the project-relative `path` matches `pattern`.
#[must_use]
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').filter(|p| !p.is_empty()).collect();
    if pattern.len() > MAX_PATTERN_PARTS || pattern.iter().filter(|p| **p == "**").count() > 4 {
        return false;
    }
    let path: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match_parts(&pattern, &path)
}

fn match_parts(pattern: &[&str], path: &[&str]) -> bool {
    // Recursion depth is bounded by the pattern's parts, which `glob_match` caps.
    let Some((first, rest)) = pattern.split_first() else {
        return path.is_empty();
    };
    if *first == "**" {
        return (0..=path.len()).any(|skip| match_parts(rest, path.get(skip..).unwrap_or(&[])));
    }
    match path.split_first() {
        Some((name, path_rest)) => {
            match_name(first.as_bytes(), name.as_bytes()) && match_parts(rest, path_rest)
        }
        None => false,
    }
}

/// `*` and `?` within one name, by the usual two-pointer walk with one backtrack point.
fn match_name(pattern: &[u8], name: &[u8]) -> bool {
    let (mut p, mut n) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == b'?' || Some(&c) == name.get(n) => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((sp, sn)) => {
                    p = sp + 1;
                    n = sn + 1;
                    star = Some((sp, sn + 1));
                }
                None => return false,
            },
        }
    }
    pattern
        .get(p..)
        .unwrap_or_default()
        .iter()
        .all(|&c| c == b'*')
}
