//! Pinyin search for the item palette: typing `zuanshi` or `zs` finds 钻石,
//! and `changjian` finds 长剑 even though its first reading is zhǎng.
//!
//! The readings come from `pinyin_data.rs` (tone-stripped, U+4E00..=U+9FFF).
//! A name is reduced once to its per-character reading lists and cached; the
//! common case is then two `contains` checks on prebuilt full-spelling and
//! initial strings, with a boundary-aware DP only for polyphonic characters.
use crate::pinyin_data::PINYIN;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const BASE: usize = 0x4E00;
const LAST: usize = 0x9FFF;
const LETTERS: &[&str] = &[
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
    "s", "t", "u", "v", "w", "x", "y", "z",
];

/// One name's search index. `full` and `abbr` use the first reading of each
/// character and cover nearly every query without a DP; `cells` holds all
/// readings for the polyphonic fallback.
struct Name {
    full: String,
    abbr: String,
    cells: Vec<&'static [&'static str]>,
}

fn cache() -> &'static Mutex<HashMap<String, Name>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Name>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The static table split once into per-character reading slices.
fn table() -> &'static Vec<Vec<&'static str>> {
    static TABLE: OnceLock<Vec<Vec<&'static str>>> = OnceLock::new();
    TABLE.get_or_init(|| PINYIN.iter().map(|entry| entry.split('/').collect()).collect())
}

/// All tone-stripped readings of a CJK character, split from the static table.
fn readings(ch: char) -> Option<&'static [&'static str]> {
    let code = ch as usize;
    if !(BASE..=LAST).contains(&code) {
        return None;
    }
    let list = table().get(code - BASE).map(Vec::as_slice).unwrap_or(&[]);
    (!list.is_empty()).then_some(list)
}

fn index_of(name: &str) -> Name {
    let mut full = String::new();
    let mut abbr = String::new();
    let mut cells: Vec<&'static [&'static str]> = Vec::new();
    for ch in name.chars() {
        if let Some(list) = readings(ch) {
            let first = list[0];
            full.push_str(first);
            abbr.push(first.as_bytes()[0] as char);
            cells.push(list);
        } else if ch.is_ascii_alphabetic() {
            let lower = ch.to_ascii_lowercase();
            full.push(lower);
            abbr.push(lower);
            let idx = (lower as u8 - b'a') as usize;
            cells.push(std::slice::from_ref(&LETTERS[idx]));
        }
        // Punctuation, spaces and digits are ignored: `zuanshi` still finds
        // "钻石剑" or "附魔钻石·剑".
    }
    Name { full, abbr, cells }
}

/// Whether an ASCII-letter query matches the name's pinyin, either as full
/// spelling (`zuanshi`) or initials (`zs`), across character boundaries.
pub fn matches(name: &str, needle: &str) -> bool {
    if needle.is_empty() || !needle.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    let mut cache = cache().lock().unwrap_or_else(|e| e.into_inner());
    let indexed = cache
        .entry(name.to_owned())
        .or_insert_with(|| index_of(name));
    if indexed.full.contains(needle) || indexed.abbr.contains(needle) {
        return true;
    }
    // Polyphonic fallback: match needle as a sequence of syllable prefixes,
    // each consumed by one character's reading (full syllable or initial).
    let bytes = needle.as_bytes();
    let n = bytes.len();
    let mut start = 0;
    while start < indexed.cells.len() {
        if !indexed.cells[start]
            .iter()
            .any(|r| r.as_bytes()[0] == bytes[0])
        {
            start += 1;
            continue;
        }
        let mut dp = vec![false; n + 1];
        dp[0] = true;
        for cell in &indexed.cells[start..] {
            for q in (0..n).rev() {
                if !dp[q] {
                    continue;
                }
                for reading in *cell {
                    let rb = reading.as_bytes();
                    if bytes[q..].starts_with(rb) {
                        dp[q + rb.len()] = true;
                    }
                    if rb[0] == bytes[q] {
                        dp[q + 1] = true;
                    }
                }
            }
            if dp[n] {
                return true;
            }
        }
        start += 1;
    }
    false
}
