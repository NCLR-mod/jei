//! Upstream JEI-style search tokens: `@mod`, `#tag`, `$tooltip`, `%creative`,
//! colour names, `-` exclusion, space-separated AND, and pinyin for plain words.
//!
//! The parser is pure; matching a token against an item uses the host's tag
//! registry for `#` and the cached name/pinyin index for everything else.
use crate::pinyin;
use mod_api::{ClientHost, ItemKey};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    /// Registry id, displayed name, or pinyin.
    Any,
    /// `@`: namespace / mod id.
    Mod,
    /// `#`: item tag membership.
    Tag,
    /// `$`: tooltip text (name, mod, id, pinyin).
    Tooltip,
    /// `%`: creative tab / category words.
    Creative,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub negated: bool,
    pub field: Field,
    pub text: String,
    /// For `#tag`, the resolved tag names to test once per item.
    pub tags: Vec<String>,
}

/// Parse a search bar into AND-ed tokens, with `-` negating a token and
/// `@`/`#`/`$`/`%` selecting a field. Quoted phrases stay together.
pub fn parse(query: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = query.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            continue;
        }
        let mut word = String::new();
        if ch == '"' {
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                word.push(c);
            }
        } else {
            word.push(ch);
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                word.push(c);
                chars.next();
            }
        }
        let mut negated = false;
        let mut rest = word.as_str();
        if rest.starts_with('-') && rest.len() > 1 {
            negated = true;
            rest = &rest[1..];
        }
        let (field, text) = match rest.as_bytes().first() {
            Some(b'@') => (Field::Mod, &rest[1..]),
            Some(b'#') => (Field::Tag, &rest[1..]),
            Some(b'$') => (Field::Tooltip, &rest[1..]),
            Some(b'%') => (Field::Creative, &rest[1..]),
            _ => (Field::Any, rest),
        };
        if !text.is_empty() {
            let lower = text.to_lowercase();
            let resolved = if field == Field::Tag {
                if lower.contains(':') {
                    vec![lower.clone()]
                } else {
                    tag_candidates(&lower)
                }
            } else {
                Vec::new()
            };
            tokens.push(Token {
                negated,
                field,
                text: lower,
                tags: resolved,
            });
        }
    }
    tokens
}

const COLOURS: &[(&str, &str)] = &[
    ("white", "白色"), ("orange", "橙色"), ("magenta", "品红"),
    ("light_blue", "浅蓝"), ("yellow", "黄色"), ("lime", "黄绿"),
    ("pink", "粉色"), ("gray", "灰色"), ("light_gray", "浅灰"),
    ("cyan", "青色"), ("purple", "紫色"), ("blue", "蓝色"),
    ("brown", "棕色"), ("green", "绿色"), ("red", "红色"), ("black", "黑色"),
];

/// Known tag names, collected from the recipe JSONs as the index is built.
/// `#planks` matches any known tag whose path contains `planks`.
/// Common tags so `#planks` works even before the recipe index has been built.
const COMMON_TAGS: &[&str] = &[
    "minecraft:planks", "minecraft:logs", "minecraft:wool", "minecraft:carpets",
    "minecraft:dyes", "minecraft:ores", "minecraft:ingots", "minecraft:nuggets",
    "minecraft:blocks", "minecraft:slabs", "minecraft:stairs", "minecraft:fences",
    "minecraft:stone", "minecraft:wooden_slabs", "minecraft:wooden_stairs",
    "minecraft:wooden_fences", "minecraft:chests", "minecraft:buttons",
    "minecraft:pressure_plates", "minecraft:doors", "minecraft:trapdoors",
    "minecraft:signs", "minecraft:banners", "minecraft:flowers", "minecraft:seeds",
    "minecraft:food", "minecraft:fish", "minecraft:music_discs",
    "c:ingots", "c:ores", "c:dusts", "c:gems", "c:planks", "c:logs",
    "c:wool", "c:stone", "c:wooden_slabs", "c:wooden_stairs",
];

fn tags() -> &'static Mutex<HashSet<String>> {
    static TAGS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    TAGS.get_or_init(|| {
        Mutex::new(COMMON_TAGS.iter().map(|tag| (*tag).to_owned()).collect())
    })
}

/// Register a `#tag` name seen in a recipe file or a data pack.
pub fn note_tag(tag: &str) {
    let mut set = tags().lock().unwrap_or_else(|e| e.into_inner());
    if !tag.starts_with('#') && !tag.is_empty() {
        set.insert(tag.to_owned());
    }
}

pub fn known_tags() -> Vec<String> {
    let mut list: Vec<String> = tags()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect();
    list.sort();
    list
}

/// Cached `registry_entry_in_tag` answers, keyed by `(item id, tag name)`.
fn tag_cache() -> &'static Mutex<HashMap<(String, String), bool>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String), bool>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The tags from `known_tags()` whose path contains `query`.
pub fn tag_candidates(query: &str) -> Vec<String> {
    let query = query.trim_start_matches('#').to_lowercase();
    known_tags()
        .into_iter()
        .filter(|tag| tag.to_lowercase().contains(&query))
        .take(12)
        .collect()
}

/// Cached namespace list for `@` completion.
fn namespaces() -> &'static Mutex<HashSet<String>> {
    static NAMESPACES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    NAMESPACES.get_or_init(Default::default)
}

pub fn note_namespace(id: &str) {
    if let Some((namespace, _)) = id.split_once(':') {
        namespaces()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(namespace.to_owned());
    }
}

pub fn namespace_candidates(query: &str) -> Vec<String> {
    let query = query.trim_start_matches('@').to_lowercase();
    let mut list: Vec<String> = namespaces()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|name| name.to_lowercase().contains(&query))
        .cloned()
        .collect();
    list.sort();
    list.truncate(12);
    list
}

fn in_tag(host: &dyn ClientHost, id: &str, tag: &str) -> bool {
    let key = (id.to_owned(), tag.to_owned());
    if let Some(&hit) = tag_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return hit;
    }
    let hit = host
        .registry_entry("minecraft:item", id)
        .and_then(|entry| host.registry_entry_in_tag(&entry, tag))
        .unwrap_or(false);
    tag_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, hit);
    hit
}

/// Match one token against one item. `key` is only used for tag membership.
pub fn token_matches(
    host: &dyn ClientHost,
    id: &str,
    lower_id: &str,
    name: &str,
    lower_name: &str,
    _key: ItemKey,
    token: &Token,
    pinyin_on: bool,
) -> bool {
    let text = &token.text;
    let plain = text.bytes().all(|b| b.is_ascii_lowercase());
    let pinyin_hit = pinyin_on && plain && pinyin::matches(name, text);
    match token.field {
        Field::Any => {
            lower_id.contains(text)
                || lower_name.contains(text)
                || pinyin_hit
                || COLOURS.iter().any(|(en, zh)| {
                    text == *en && (lower_id.contains(en) || lower_name.contains(zh))
                })
        }
        Field::Mod => id
            .split_once(':')
            .is_some_and(|(namespace, _)| namespace.to_lowercase().contains(text)),
        Field::Tooltip => {
            lower_id.contains(text) || lower_name.contains(text) || pinyin_hit
        }
        Field::Creative => {
            // No creative-tab publication in the client host: match the item's
            // category words in its id and displayed name.
            lower_id.contains(text) || lower_name.contains(text)
        }
        Field::Tag => token.tags.iter().any(|tag| in_tag(host, id, tag)),
    }
}

/// All tokens must match, and no negated token may match.
pub fn matches(
    host: &dyn ClientHost,
    id: &str,
    lower_id: &str,
    name: &str,
    lower_name: &str,
    key: ItemKey,
    tokens: &[Token],
    pinyin_on: bool,
) -> bool {
    tokens.iter().all(|token| {
        let hit = token_matches(host, id, lower_id, name, lower_name, key, token, pinyin_on);
        if token.negated { !hit } else { hit }
    })
}
