//! Server recipe enumeration via `client_packet_body` (the raw body of
//! `minecraft:update_recipes`), plus `bookmarks.ini` compatibility.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use mod_api::{ClientHost, ClientPacketBodyEvent};

use crate::config_gui;

const BOOKMARKS_INI: &str = "config/jei/bookmarks.ini";

#[derive(Default)]
pub struct ServerStats {
    pub kinds: HashSet<String>,
    pub serializers: HashSet<String>,
    pub seen: bool,
    pub dirty: bool,
    pub bookmarks: usize,
}

pub fn stats_state() -> &'static Mutex<ServerStats> {
    static S: OnceLock<Mutex<ServerStats>> = OnceLock::new();
    S.get_or_init(Default::default)
}

pub fn stats() -> (usize, usize, usize) {
    let st = stats_state().lock().unwrap_or_else(|e| e.into_inner());
    (
        st.kinds.len(),
        st.serializers.len(),
        st.bookmarks,
    )
}

/// Refresh the discovered server recipe kinds from the engine's own recipe
/// table (`RecipesHost::recipe_types`), which covers vanilla, content mods and
/// everything `datapack_sync` received from the server.
pub fn refresh_from_host(host: &dyn ClientHost) {
    let mut st = stats_state().lock().unwrap_or_else(|e| e.into_inner());
    st.seen = true;
    st.kinds.clear();
    st.serializers.clear();
    for kind in host.recipe_types().iter() {
        if let Some((ns, _)) = kind.split_once(':') {
            st.kinds.insert(ns.to_owned());
        }
        st.serializers.insert(kind.clone());
    }
    st.dirty = true;
    let _ = host;
}

/// Read the `minecraft:update_recipes` play packet body in the engine's native
/// (26.3 / protocol 777) wire format. Unlike 1.21.1's 767 packet, this packet
/// carries recipe *property sets* (`key` + item ids) and stonecutter displays,
/// not serializer/id/NBT triples; recording the property-set keys complements
/// `refresh_from_host` for server-provided recipe namespaces.
pub fn on_packet_body(host: &mut dyn ClientHost, event: &mut ClientPacketBodyEvent<'_>) {
    if event.packet.id.to_string() != "minecraft:update_recipes" {
        return;
    }
    let mut reader = Reader::new(event.body);
    let Some(sets) = reader.varint() else { return };
    if !(0..=50_000).contains(&sets) {
        return;
    }
    let mut keys = Vec::new();
    for _ in 0..sets {
        let Some(key) = reader.string() else { return };
        let Some(items) = reader.varint() else { return };
        if !(0..=100_000).contains(&items) {
            return;
        }
        for _ in 0..items {
            if reader.varint().is_none() {
                return;
            }
        }
        if let Some((ns, _)) = key.split_once(':') {
            keys.push(ns.to_owned());
        } else {
            keys.push(key.to_owned());
        }
    }
    let mut st = stats_state().lock().unwrap_or_else(|e| e.into_inner());
    st.seen = true;
    for k in keys {
        st.kinds.insert(k);
    }
    st.dirty = true;
    let _ = host;
}

/// Read upstream JEI's `config/jei/bookmarks.ini` (`+id` / `-id` lines) into
/// the mod's bookmark list.
pub fn take_dirty() -> bool {
    let mut st = stats_state().lock().unwrap_or_else(|e| e.into_inner());
    std::mem::replace(&mut st.dirty, false)
}

pub fn load_bookmarks_ini(host: &dyn ClientHost, bookmarks: &mut Vec<String>) {
    let Ok(path) = mod_api::ConfigPath::try_from(BOOKMARKS_INI.to_owned()) else {
        return;
    };
    let Ok(bytes) = host.config_files().read(&path) else {
        return;
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return;
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(id) = line.strip_prefix('+') {
            let id = id.trim();
            if !id.is_empty() && !bookmarks.iter().any(|b| b == id) {
                bookmarks.push(id.to_owned());
            }
        } else if let Some(id) = line.strip_prefix('-') {
            bookmarks.retain(|b| b != id.trim());
        }
    }
    stats_state().lock().unwrap_or_else(|e| e.into_inner()).bookmarks = bookmarks.len();
}

/// Write back `config/jei/bookmarks.ini` alongside the native state file.
pub fn save_bookmarks_ini(host: &dyn ClientHost, bookmarks: &[String]) {
    let mut text = String::new();
    for id in bookmarks {
        text.push('+');
        text.push_str(id);
        text.push('\n');
    }
    stats_state().lock().unwrap_or_else(|e| e.into_inner()).bookmarks = bookmarks.len();
    if let Ok(path) = mod_api::ConfigPath::try_from(BOOKMARKS_INI.to_owned()) {
        let _ = host.config_files().write(&path, text.as_bytes());
    }
}

pub fn open_config(host: &mut dyn ClientHost) -> bool {
    if host.mod_screen() == Some(config_gui::SCREEN_ID) {
        host.mod_screen_close(config_gui::SCREEN_ID);
        config_gui::set_active(false);
        false
    } else if host.mod_screen_open(config_gui::SCREEN_ID) {
        config_gui::set_active(true);
        true
    } else {
        false
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, at: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        if end > self.b.len() {
            return None;
        }
        let out = &self.b[self.at..end];
        self.at = end;
        Some(out)
    }
    fn varint(&mut self) -> Option<i32> {
        let mut value = 0i32;
        for i in 0..5 {
            let byte = *self.take(1)?.first()?;
            value |= i32::from(byte & 0x7F) << (7 * i);
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    fn string(&mut self) -> Option<&'a str> {
        let len = usize::try_from(self.varint()?).ok()?;
        if len > 32767 {
            return None;
        }
        std::str::from_utf8(self.take(len)?).ok()
    }
    fn identifier(&mut self) -> Option<&'a str> {
        self.string()
    }
    fn skip_nbt(&mut self, depth: u8) -> bool {
        if depth > 16 {
            return false;
        }
        let Some(&tag) = self.take(1).and_then(|s| s.first()) else {
            return false;
        };
        if tag == 0 {
            return true;
        }
        // Root compound carries a name; subsequent entries carry a name too.
        if self.string().is_none() {
            return false;
        }
        self.skip_payload(tag, depth)
    }
    fn skip_payload(&mut self, tag: u8, depth: u8) -> bool {
        match tag {
            1 | 2 | 3 | 4 | 5 | 6 => self.take(match tag {
                1 | 2 => 2,
                3 | 5 => 4,
                _ => 8,
            }).is_some(),
            7 | 11 => {
                let Some(n) = self.varint() else { return false };
                let Ok(n) = usize::try_from(n) else { return false };
                let width = if tag == 7 { 1 } else { 4 };
                self.take(n.saturating_mul(width)).is_some()
            }
            8 => self.string().is_some(),
            9 => {
                let Some(elem) = self.take(1).and_then(|s| s.first()) else { return false };
                let Some(n) = self.varint() else { return false };
                let Ok(n) = usize::try_from(n) else { return false };
                if n > 100_000 {
                    return false;
                }
                for _ in 0..n {
                    if !self.skip_payload(*elem, depth + 1) {
                        return false;
                    }
                }
                true
            }
            10 => loop {
                let Some(&child) = self.take(1).and_then(|s| s.first()) else { return false };
                if child == 0 {
                    return true;
                }
                if self.string().is_none() || !self.skip_payload(child, depth + 1) {
                    return false;
                }
            },
            12 => {
                let Some(n) = self.varint() else { return false };
                let Ok(n) = usize::try_from(n) else { return false };
                self.take(n.saturating_mul(8)).is_some()
            }
            _ => false,
        }
    }
}
