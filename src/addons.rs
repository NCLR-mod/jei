//! Cross-mod recipe categories, JER-style resource pages and JEA-style
//! advancement pages.
//!
//! The engine already exposes every registered recipe type (`recipe_types`) and
//! declared custom book category (`recipe_book_category`), but a Java-style
//! `IModPlugin` cannot call into a wasm viewer. Three channels replace it:
//!
//! 1. `jei:*` cross-mod events over `ClientHost::emit_mod_event` / `mod_event`:
//!    another wasm mod registers a category and its entries at runtime.
//! 2. Declarative JSON under `config/jei/categories/`, `config/jei/jer/`,
//!    `config/jei/jea/` and `assets/<ns>/jei/categories/*.json` (resource
//!    packs), so a non-wasm content pack can ship JEI/JER/JEA pages too.
//! 3. The engine's own `recipe_book_category` / `recipe_catalysts` / `panel_recipes`
//!    metadata, plus JEA's `minecraft:update_advancements` packet body.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use mod_api::{ClientHost, ClientPacketBodyEvent, ConfigPath, Identifier, PackType};
use serde_json::Value;

use crate::index::{Cells, Entry, Lookup};
use mod_api::{ItemStack, ItemKey};

/// A category tab shown in the recipe window.
#[derive(Clone, Debug)]
pub struct Category {
    pub id: String,
    pub title: String,
    pub icon: String,
}
impl Category {
    fn new(id: impl Into<String>, title: impl Into<String>, icon: impl Into<String>) -> Self {
        Self { id: id.into(), title: title.into(), icon: icon.into() }
    }
}

#[derive(Default)]
pub struct Addons {
    pub categories: BTreeMap<String, Category>,
    pub entries: BTreeMap<String, Vec<Entry>>,
    /// Advancements decoded from `minecraft:update_advancements`.
    pub advancements: BTreeMap<String, Advancement>,
    /// Whether the local category/resource files were read this session.
    pub files_loaded: bool,
    /// Whether the built-in JER resource pages were generated.
    pub jer_built: bool,
}

#[derive(Clone, Debug)]
pub struct Advancement {
    pub id: String,
    pub title: String,
    pub description: String,
    pub criteria: Vec<String>,
    pub unlocked: bool,
}

pub fn state() -> &'static Mutex<Addons> {
    static S: OnceLock<Mutex<Addons>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Emitted `jei:*` event names used by other mods.
const REGISTER_CATEGORY: &str = "jei:register_category";
const REGISTER_ENTRIES: &str = "jei:register_entries";
const UNREGISTER_CATEGORY: &str = "jei:unregister_category";
const REGISTER_RESOURCES: &str = "jei:register_resources";
const REGISTER_ADVANCEMENTS: &str = "jei:register_advancements";

/// Called from `Hooks::mod_event` for every cross-mod event. Non-`jei:` events
/// are ignored. Other mods call `host.emit_mod_event("jei:register_category",
/// r#"{"id":"mymod:crusher","title":"Crusher","icon":"mymod:crusher"}"#)`.
pub fn on_mod_event(name: &str, payload: &str) {
    let Ok(value) = serde_json::from_str::<Value>(payload) else { return };
    let mut changed = false;
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    match name {
        REGISTER_CATEGORY => {
            let Some(id) = value.get("id").and_then(Value::as_str) else { return };
            if !valid_id(id) { return; }
            let title = value.get("title").and_then(Value::as_str).unwrap_or(id).to_owned();
            let icon = value.get("icon").and_then(Value::as_str)
                .or_else(|| value.get("catalyst").and_then(Value::as_str))
                .unwrap_or("minecraft:book").to_owned();
            st.categories.insert(id.to_owned(), Category::new(id, title, icon));
            st.entries.entry(id.to_owned()).or_default();
            changed = true;
        }
        REGISTER_ENTRIES => {
            let Some(id) = value.get("id").and_then(Value::as_str) else { return };
            if !valid_id(id) { return; }
            st.categories.entry(id.to_owned()).or_insert_with(|| Category::new(id, id, "minecraft:book"));
            if let Some(items) = value.get("entries").and_then(Value::as_array) {
                let list = st.entries.entry(id.to_owned()).or_default();
                for item in items {
                    if let Some(entry) = json_entry(id, item) {
                        if !list.iter().any(|e| e.id == entry.id) { list.push(entry); }
                    }
            changed = true;
                }
            }
        }
        UNREGISTER_CATEGORY => {
            if let Some(id) = value.get("id").and_then(Value::as_str) {
                st.categories.remove(id);
                st.entries.remove(id);
                changed = true;
            }
        }
        REGISTER_RESOURCES => {
            let _ = parse_resources(&mut st, &value, false);
            changed = true;
        }
        REGISTER_ADVANCEMENTS => {
            let _ = parse_advancements(&mut st, &value);
            changed = true;
        }
        _ => {}
    }
    if changed { bump(); }
}

fn valid_id(id: &str) -> bool {
    id.len() <= 128 && id.contains(':') && id.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':')
    })
}

/// Registers the custom recipe categories declared by enabled mods in the
/// engine's own recipe book metadata, with their catalyst icons.
pub fn register_host_categories(host: &mut dyn ClientHost) {
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    for kind in host.recipe_types().iter() {
        if !kind.contains(':') { continue; }
        let Some(book) = host.recipe_book_category(kind) else { continue };
        let id = if book.id.contains(':') { book.id.clone() } else { format!("{kind}:book") };
        let icon = book.icon.clone();
        st.categories.entry(id.clone()).or_insert_with(|| {
            Category::new(id.clone(), kind.rsplit(':').next().unwrap_or(kind), icon)
        });
        let catalyst = host.recipe_catalysts(kind).into_iter().next()
            .unwrap_or_else(|| book.icon.clone());
        if st.categories.get(&id).is_some_and(|c| c.icon == "minecraft:book") {
            st.categories.get_mut(&id).map(|c| c.icon = catalyst);
        }
    }
}

/// Reads category, JER and JEA declarations from the config/data folders and
/// from client resource packs. Called once per session and on `/jei reload`.
pub fn load_files(host: &dyn ClientHost) {
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    st.files_loaded = true;
    // Config folder: config/jei/categories/*.json, jer/*.json, jea/*.json.
    for folder in ["jei/categories", "jei/jer", "jei/jea"] {
        read_folder(host.config_files(), folder, &mut st);
    }
    // Mod-owned data root: categories/*.json, jer/*.json, jea/*.json.
    for folder in ["categories", "jer", "jea"] {
        read_folder(host.data_files(), folder, &mut st);
    }
    // Resource packs: assets/<ns>/jei/categories/*.json (pack-provided pages).
    for id in host.list_resources(PackType::ClientResources, "jei/categories", ".json") {
        if let Some(bytes) = host.resource(PackType::ClientResources, &id)
            && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
        {
            read_document(&mut st, &value);
        }
    }
    drop(st);
    bump();
}

fn read_folder(files: &dyn mod_api::ConfigFiles, folder: &str, st: &mut Addons) {
    let Ok(dir) = ConfigPath::new(folder) else { return };
    let mut after: Option<String> = None;
    for _ in 0..8 {
        let Ok(page) = files.list(&dir, after.as_deref(), 64) else { return };
        if page.is_empty() { return; }
        for entry in &page {
            if !entry.name.ends_with(".json") { continue; }
            let path = format!("{folder}/{}", entry.name);
            let Ok(file) = ConfigPath::new(&path) else { continue };
            if let Ok(bytes) = files.read(&file)
                && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
            {
                read_document(st, &value);
            }
        }
        after = page.last().map(|e| e.name.clone());
    }
}

/// One JSON file may declare a single category, a JER resource bundle, a JEA
/// advancement bundle, or a `{"categories":[...],"entries":[...]}` document.
fn read_document(st: &mut Addons, value: &Value) {
    if let Some(list) = value.get("categories").and_then(Value::as_array) {
        for item in list {
            if let Some(id) = item.get("id").and_then(Value::as_str) && valid_id(id) {
                let title = item.get("title").and_then(Value::as_str).unwrap_or(id).to_owned();
                let icon = item.get("icon").and_then(Value::as_str).unwrap_or("minecraft:book").to_owned();
                st.categories.insert(id.to_owned(), Category::new(id, title, icon));
            }
        }
    }
    if let Some(list) = value.get("entries").and_then(Value::as_array) {
        let category = value.get("id").and_then(Value::as_str).unwrap_or("jei:custom");
        if !valid_id(category) { return; }
        st.categories.entry(category.to_owned())
            .or_insert_with(|| Category::new(category, category, "minecraft:book"));
        let target = st.entries.entry(category.to_owned()).or_default();
        for item in list {
            if let Some(entry) = json_entry(category, item)
                && !target.iter().any(|e| e.id == entry.id)
            { target.push(entry); }
        }
    }
    let _ = parse_resources(st, value, true);
    let _ = parse_advancements(st, value);
}

/// Converts a JSON entry into the same `Entry` shape the recipe page draws.
/// `{"id":"...","title":"...","input":"...","output":"...","info":["..."]}`.
fn json_entry(category: &str, value: &Value) -> Option<Entry> {
    let id = value.get("id").and_then(Value::as_str).unwrap_or("");
    let title = value.get("title").and_then(Value::as_str).unwrap_or("").to_owned();
    let info = value.get("info")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(|v| v.as_str()).map(str::to_owned).collect())
        .unwrap_or_default();
    let output = value.get("output").and_then(Value::as_str).unwrap_or("");
    let slots: Vec<String> = match value.get("inputs") {
        Some(Value::Array(items)) => items.iter().filter_map(|v| v.as_str()).map(str::to_owned).collect(),
        _ => value.get("input").and_then(Value::as_str).map(|s| vec![s.to_owned()]).unwrap_or_default(),
    };
    if output.is_empty() && slots.is_empty() && title.is_empty() { return None; }
    Some(Entry {
        id: if id.is_empty() { format!("jei-addon:{category}:{title}") } else { id.to_owned() },
        cells: if slots.len() > 1 { Cells::Three } else { Cells::One },
        slots: vec![],
        fluids: vec![],
        variants: vec![],
        inputs: slots,
        output: None,
        output_id: output.to_owned(),
        time: None,
        info,
        title,
    })
}

/// JER data bundle: `{"ores":[...],"mob_drops":[...],"block_drops":[...],
/// "enchantments":[...],"plants":[...]}`.
fn parse_resources(st: &mut Addons, value: &Value, replace: bool) -> bool {
    let mut handled = false;
    let mut batches: Vec<(&str, Vec<Entry>)> = Vec::new();
    for (field, category, prefix) in [
        ("ores", "jer:ores", "ore"),
        ("mob_drops", "jer:mob_drops", "mob"),
        ("block_drops", "jer:block_drops", "block"),
        ("plants", "jer:plants", "plant"),
        ("enchantments", "jer:enchantments", "enchant"),
    ] {
        let Some(items) = value.get(field).and_then(Value::as_array) else { continue };
        handled = true;
        let mut entries = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let Some(title) = item.get("title").or_else(|| item.get("id")).and_then(Value::as_str) else { continue };
            let info = item.get("info")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(|v| v.as_str()).map(str::to_owned).collect())
                .unwrap_or_else(|| {
                    let mut lines = Vec::new();
                    for key in ["dimension", "min_y", "max_y", "biomes", "chance", "source", "max_level"] {
                        if let Some(v) = item.get(key) {
                            lines.push(format!("{key}: {}", v.as_str().unwrap_or(&v.to_string())));
                        }
                    }
                    lines
                });
            let output = item.get("output").or_else(|| item.get("item")).or_else(|| item.get("block"))
                .and_then(Value::as_str).unwrap_or("").to_owned();
            let inputs = item.get("inputs")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(|v| v.as_str()).map(str::to_owned).collect())
                .unwrap_or_default();
            entries.push(Entry {
                id: format!("jei-addon:{category}:{prefix}:{index}"),
                cells: Cells::One,
                slots: vec![],
                fluids: vec![],
                variants: vec![],
                inputs,
                output: None,
                output_id: output.clone(),
                time: None,
                info,
                title: title.to_owned(),
            });
        }
        batches.push((category, entries));
    }
    if handled {
        for (category, entries) in batches {
            st.categories.entry(category.to_owned())
                .or_insert_with(|| Category::new(category, category, "minecraft:book"));
            if replace {
                st.entries.insert(category.to_owned(), entries);
            } else {
                let target = st.entries.entry(category.to_owned()).or_default();
                for entry in entries {
                    if !target.iter().any(|e| e.title == entry.title) { target.push(entry); }
                }
            }
        }
    }
    handled
}

/// JEA data bundle: `{"advancements":[{"id":"...","title":"...",
/// "description":"...","criteria":["..."],"unlocked":false}]}`.
fn parse_advancements(st: &mut Addons, value: &Value) -> bool {
    let Some(items) = value.get("advancements").and_then(Value::as_array) else { return false };
    st.categories.entry("jea:advancements".to_owned())
        .or_insert_with(|| Category::new("jea:advancements", "Advancements", "minecraft:book"));
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str) else { continue };
        let title = item.get("title").and_then(Value::as_str).unwrap_or(id).to_owned();
        let description = item.get("description").and_then(Value::as_str).unwrap_or("").to_owned();
        let criteria = item.get("criteria")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(|v| v.as_str()).map(str::to_owned).collect())
            .unwrap_or_default();
        let unlocked = item.get("unlocked").and_then(Value::as_bool).unwrap_or(false);
        st.advancements.insert(id.to_owned(), Advancement { id: id.to_owned(), title, description, criteria, unlocked });
    }
    true
}

/// Reads the 26.3 (protocol 777) `minecraft:update_advancements` re-encoded
/// body. It carries every advancement the server knows, including locked ones,
/// along with their display text and criterion progress — the same data JEA
/// needs. Unparseable payloads are ignored rather than disturbing the game.
pub fn on_packet_body(host: &mut dyn ClientHost, event: &mut ClientPacketBodyEvent<'_>) {
    if event.packet.id.to_string() != "minecraft:update_advancements" { return; }
    let mut r = Reader::new(event.body);
    let Some(reset) = r.bool() else { return };
    let Some(added) = r.varint() else { return };
    if added > 8192 { return; }
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    if reset { st.advancements.clear(); }
    let mut newly_added = Vec::new();
    for _ in 0..added {
        let Some(id) = r.string(32767) else { return };
        let Some(has_parent) = r.bool() else { return };
        if has_parent && r.string(32767).is_none() { return; }
        let Some(has_display) = r.bool() else { return };
        let (mut title, mut description) = (String::new(), String::new());
        if has_display {
            if let Some(t) = r.nbt_text(host) { title = t; }
            if let Some(d) = r.nbt_text(host) { description = d; }
            // The icon is an ItemStackTemplate. Vanilla advancement icons have
            // no component patch, so positive == 0 and negative == 0; anything
            // else is skipped conservatively to stay in sync with the body.
            let Some(_count) = r.varint() else { return };
            let Some(_item) = r.varint() else { return };
            let Some(positive) = r.varint() else { return };
            let Some(negative) = r.varint() else { return };
            if positive > 0 || negative > 0 { return; }
            let Some(_frame) = r.varint() else { return };
            let Some(flags) = r.i32() else { return };
            if flags & 1 != 0 && r.string(32767).is_none() { return; }
        }
        let Some(groups) = r.varint() else { return };
        if groups > 64 { return; }
        let mut criteria = Vec::new();
        for _ in 0..groups {
            let Some(k) = r.varint() else { return };
            if k > 64 { return; }
            for _ in 0..k {
                let Some(name) = r.string(32767) else { return };
                criteria.push(name);
            }
        }
        if r.bool().is_none() || r.f32().is_none() || r.f32().is_none() { return; }
        newly_added.push(Advancement { id: id.clone(), title, description, criteria, unlocked: false });
    }
    for adv in newly_added {
        st.advancements.insert(adv.id.clone(), adv);
    }
    let Some(removed) = r.varint() else { return };
    if removed > 8192 { return; }
    for _ in 0..removed {
        let Some(id) = r.string(32767) else { return };
        st.advancements.remove(&id);
    }
    let Some(progress_count) = r.varint() else { return };
    if progress_count > 8192 { return; }
    for _ in 0..progress_count {
        let Some(id) = r.string(32767) else { return };
        let Some(k) = r.varint() else { return };
        if k > 256 { return; }
        for _ in 0..k {
            if r.string(32767).is_none() { return; }
            let Some(obtained) = r.bool() else { return };
            if obtained && r.i64().is_none() { return; }
        }
        if let Some(adv) = st.advancements.get_mut(&id) {
            adv.unlocked = true;
        }
    }
    st.categories.entry("jea:advancements".to_owned())
        .or_insert_with(|| Category::new("jea:advancements", "Advancements", "minecraft:book"));
    let list = jea_entries(&st);
    st.entries.insert("jea:advancements".to_owned(), list);
    bump();
    // Note: criterion obtain timestamps are not read here; the presence of an
    // advancement in the progress list marks it unlocked, matching JEA's view.
    let _ = host;
}

fn jea_entries(st: &Addons) -> Vec<Entry> {
    st.advancements.values().map(|adv| {
        let mut info = vec![adv.title.clone()];
        if !adv.description.is_empty() { info.push(adv.description.clone()); }
        info.push(format!("Status: {}", if adv.unlocked { "unlocked" } else { "locked" }));
        if !adv.criteria.is_empty() { info.push(format!("Criteria: {}", adv.criteria.join(", "))); }
        Entry {
            id: format!("jei-addon:jea:{}", adv.id),
            cells: Cells::One,
            slots: vec![],
            fluids: vec![],
            variants: vec![],
            inputs: vec![],
            output: None,
            output_id: adv.id.clone(),
            time: None,
            info,
            title: adv.title.clone(),
        }
    }).collect()
}

/// Generates JER-style default resource pages from the engine's item registry
/// when no external JER data pack is installed, then converts every addon
/// category into `(kind, entries)` pairs for the main recipe index.
pub fn build(host: &dyn ClientHost, lookup: &Lookup) -> Vec<(String, Vec<Entry>)> {
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    if !st.jer_built {
        st.jer_built = true;
        build_default_jer(host, &mut st);
    }
    if !st.files_loaded {
        drop(st);
        load_files(host);
        st = state().lock().unwrap_or_else(|e| e.into_inner());
    }
    let mut out: Vec<(String, Vec<Entry>)> = Vec::new();
    for (category, defaults) in [
        ("jer:ores", "Ore distribution"),
        ("jer:mob_drops", "Mob drops"),
        ("jer:block_drops", "Block drops"),
        ("jer:plants", "Plants & crops"),
        ("jer:enchantments", "Enchantments"),
    ] {
        st.categories.entry(category.to_owned())
            .or_insert_with(|| Category::new(category, defaults, "minecraft:book"));
    }
    if !st.advancements.is_empty() {
        st.categories.entry("jea:advancements".to_owned())
            .or_insert_with(|| Category::new("jea:advancements", "Advancements", "minecraft:book"));
        let list = jea_entries(&st);
    st.entries.insert("jea:advancements".to_owned(), list);
    }
    // Resolve icon/item stacks through the registry once per entry.
    for (category, list) in &st.entries {
        let mut resolved = Vec::with_capacity(list.len());
        for entry in list {
            let mut e = entry.clone();
            for id in &e.inputs {
                if let Some(stack) = lookup.stack(id) { e.slots.push(Some(stack)); break; }
            }
            e.slots.resize(if e.cells == Cells::Three { 3 } else { 1 }, None);
            if e.output.is_none() && let Some(stack) = lookup.stack(&e.output_id) {
                e.output = Some(stack);
            }
            resolved.push(e);
        }
        out.push((category.clone(), resolved));
    }
    out
}

/// Built-in JER reference data, generated from the item registry so an
/// unconfigured instance still has ore ranges and common mob drops.
fn build_default_jer(host: &dyn ClientHost, st: &mut Addons) {
    let ores: &[(&str, i32, i32, &str)] = &[
        ("coal_ore", 0, 192, "Overworld · stone"),
        ("deepslate_coal_ore", 0, 192, "Overworld · deepslate"),
        ("iron_ore", 0, 192, "Overworld · stone"),
        ("deepslate_iron_ore", 0, 192, "Overworld · deepslate"),
        ("copper_ore", 0, 112, "Overworld · stone"),
        ("deepslate_copper_ore", 0, 112, "Overworld · deepslate"),
        ("gold_ore", -64, 32, "Overworld · stone"),
        ("deepslate_gold_ore", -64, 32, "Overworld · deepslate"),
        ("redstone_ore", -64, 16, "Overworld · stone"),
        ("deepslate_redstone_ore", -64, 16, "Overworld · deepslate"),
        ("lapis_ore", -64, 64, "Overworld · stone"),
        ("deepslate_lapis_ore", -64, 64, "Overworld · deepslate"),
        ("diamond_ore", -64, 16, "Overworld · stone"),
        ("deepslate_diamond_ore", -64, 16, "Overworld · deepslate"),
        ("emerald_ore", -16, 480, "Overworld · mountains"),
        ("deepslate_emerald_ore", -16, 480, "Overworld · mountains"),
        ("nether_quartz_ore", 0, 127, "The Nether · netherrack"),
        ("nether_gold_ore", 0, 127, "The Nether · netherrack"),
        ("ancient_debris", -64, 16, "The Nether · deepslate / blackstone"),
    ];
    let mut ore_list = st.entries.remove("jer:ores").unwrap_or_default();
    for (name, min_y, max_y, note) in ores {
        let id = format!("minecraft:{name}");
        if !ore_list.iter().any(|e| e.output_id == id)
            && host.item_keys().iter().any(|k| k.id(host) == id)
        {
            ore_list.push(Entry {
                id: format!("jei-addon:jer:ore:{id}"),
                cells: Cells::One,
                slots: vec![],
                fluids: vec![],
                variants: vec![],
                inputs: vec![],
                output: None,
                output_id: id.clone(),
                time: None,
                info: vec![id.clone(), format!("Y: {min_y}..{max_y}"), (*note).to_owned(),
                           "Default reference range · override in config/jei/jer/data.json".to_owned()],
                title: name.replace('_', " "),
            });
        }
    }
    st.entries.insert("jer:ores".to_owned(), ore_list);

    let drops: &[(&str, &[(&str, &str)])] = &[
        ("minecraft:zombie", &[("minecraft:rotten_flesh", "100% · 0–2")]),
        ("minecraft:skeleton", &[("minecraft:bone", "100% · 0–2"), ("minecraft:arrow", "100% · 0–2")]),
        ("minecraft:creeper", &[("minecraft:gunpowder", "100% · 0–2")]),
        ("minecraft:spider", &[("minecraft:string", "100% · 0–2"), ("minecraft:spider_eye", "33%")]),
        ("minecraft:enderman", &[("minecraft:ender_pearl", "100% · 0–1")]),
        ("minecraft:blaze", &[("minecraft:blaze_rod", "100% · 0–1")]),
        ("minecraft:wither_skeleton", &[("minecraft:nether_star", "2.5%"), ("minecraft:coal", "100% · 0–1")]),
        ("minecraft:ghast", &[("minecraft:ghast_tear", "100% · 0–1"), ("minecraft:gunpowder", "100% · 0–2")]),
        ("minecraft:slime", &[("minecraft:slime_ball", "100% · 0–2")]),
        ("minecraft:cow", &[("minecraft:leather", "100% · 0–2"), ("minecraft:raw_beef", "100% · 0–3")]),
        ("minecraft:pig", &[("minecraft:raw_porkchop", "100% · 0–3")]),
        ("minecraft:chicken", &[("minecraft:raw_chicken", "100% · 0–2"), ("minecraft:feather", "100% · 0–2")]),
        ("minecraft:sheep", &[("minecraft:wool", "100% · 1"), ("minecraft:raw_mutton", "100% · 0–2")]),
    ];
    let mut drop_list = st.entries.remove("jer:mob_drops").unwrap_or_default();
    for (mob, items) in drops {
        if drop_list.iter().any(|e| e.output_id == *mob) { continue; }
        let mut info = vec![(*mob).to_owned()];
        for (item, chance) in *items {
            info.push(format!("{item} · {chance}"));
        }
        info.push("Default reference drop · override in config/jei/jer/data.json".to_owned());
        drop_list.push(Entry {
            id: format!("jei-addon:jer:mob:{mob}"),
            cells: Cells::One,
            slots: vec![],
            fluids: vec![],
            variants: vec![],
            inputs: vec![(*mob).to_owned()],
            output: None,
            output_id: items.first().map_or(String::new(), |(id, _)| (*id).to_owned()),
            time: None,
            info,
            title: mob.rsplit(':').next().unwrap_or(mob).replace('_', " "),
        });
    }
    st.entries.insert("jer:mob_drops".to_owned(), drop_list);
    bump();
}

/// A small bounded play-packet body reader for `minecraft:update_advancements`.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self { Self { bytes, at: 0 } }
    fn varint(&mut self) -> Option<u32> {
        let mut result = 0u32;
        for shift in (0..35).step_by(7) {
            let byte = *self.bytes.get(self.at)?;
            self.at += 1;
            result |= u32::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 { return Some(result); }
        }
        None
    }
    fn bool(&mut self) -> Option<bool> { Some(*self.bytes.get(self.at)? != 0).map(|v| { self.at += 1; v }) }
    fn i32(&mut self) -> Option<i32> { Some(self.varint()? as i32) }
    fn i64(&mut self) -> Option<i64> {
        let bytes: [u8; 8] = self.bytes.get(self.at..self.at + 8)?.try_into().ok()?;
        self.at += 8;
        Some(i64::from_le_bytes(bytes))
    }
    fn f32(&mut self) -> Option<f32> {
        let bytes: [u8; 4] = self.bytes.get(self.at..self.at + 4)?.try_into().ok()?;
        self.at += 4;
        Some(f32::from_le_bytes(bytes))
    }
    fn string(&mut self, max: usize) -> Option<String> {
        let len = self.varint()? as usize;
        if len > max { return None; }
        let raw = self.bytes.get(self.at..self.at + len)?;
        self.at += len;
        String::from_utf8(raw.to_vec()).ok()
    }
    /// Reads one NBT compound and extracts a text/translate key from it,
    /// skipping the rest of the tag tree. Returns `None` on malformed NBT.
    fn nbt_text(&mut self, host: &dyn ClientHost) -> Option<String> {
        let tag = *self.bytes.get(self.at)?;
        self.at += 1;
        if tag != 10 { return None; } // expected compound
        let _name = self.nbt_string()?;
        let mut found = String::new();
        self.nbt_compound(host, 0, &mut found)?;
        Some(found)
    }
    fn nbt_string(&mut self) -> Option<String> {
        let len = u16::from_le_bytes(self.bytes.get(self.at..self.at + 2)?.try_into().ok()?) as usize;
        self.at += 2;
        let raw = self.bytes.get(self.at..self.at + len)?;
        self.at += len;
        String::from_utf8(raw.to_vec()).ok()
    }
    fn nbt_compound(&mut self, host: &dyn ClientHost, depth: u8, found: &mut String) -> Option<()> {
        if depth > 4 { return None; }
        loop {
            let kind = *self.bytes.get(self.at)?;
            self.at += 1;
            if kind == 0 { return Some(()); }
            let name = self.nbt_string()?;
            if name == "text" && kind == 8 {
                let value = self.nbt_string()?;
                if found.is_empty() { *found = value; }
                continue;
            }
            if name == "translate" && kind == 8 {
                let key = self.nbt_string()?;
                *found = host.translate(&key).unwrap_or(key);
                continue;
            }
            self.nbt_skip(kind, depth + 1)?;
        }
    }
    fn nbt_skip(&mut self, kind: u8, depth: u8) -> Option<()> {
        if depth > 8 { return None; }
        match kind {
            1 | 8 => { self.at = self.at.checked_add(2)?; let len = u16::from_le_bytes(self.bytes.get(self.at-2..self.at)?.try_into().ok()?) as usize; self.at = self.at.checked_add(len)?; }
            2 => self.at = self.at.checked_add(2)?,
            3 | 4 => self.at = self.at.checked_add(4)?,
            5 | 6 => self.at = self.at.checked_add(8)?,
            7 | 12 => self.at = self.at.checked_add(self.bytes.get(self.at..self.at+1)?[0] as usize)?,
            9 => {
                let elem = *self.bytes.get(self.at)?; self.at += 1;
                let count = i32::from_le_bytes(self.bytes.get(self.at..self.at+4)?.try_into().ok()?);
                self.at += 4;
                if !(0..=1024).contains(&count) { return None; }
                for _ in 0..count { self.nbt_skip(elem, depth + 1)?; }
            }
            10 => {
                loop {
                    let k = *self.bytes.get(self.at)?; self.at += 1;
                    if k == 0 { break; }
                    let _ = self.nbt_string()?;
                    self.nbt_skip(k, depth + 1)?;
                }
            }
            11 => {
                let count = i32::from_le_bytes(self.bytes.get(self.at..self.at+4)?.try_into().ok()?);
                self.at += 4;
                if !(0..=4096).contains(&count) { return None; }
                for _ in 0..count {
                    let k = *self.bytes.get(self.at)?; self.at += 1;
                    self.nbt_skip(k, depth + 1)?;
                }
            }
            _ => return None,
        }
        Some(())
    }
}

/// A searchable palette row for an addon category page, drawn alongside real
/// items in the self-drawn palette so advancements and resources can be found
/// by typing their title or description in JEI's search box.
#[derive(Clone)]
pub struct VirtualItem {
    pub category: String,
    pub entry_id: String,
    pub name: String,
    pub title: String,
    pub icon: Option<ItemStack>,
    pub info: Vec<String>,
}

pub fn virtual_items(lookup: &Lookup) -> Vec<VirtualItem> {
    let st = state().lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for (category, list) in &st.entries {
        let fallback: Option<ItemKey> = st.categories.get(category)
            .and_then(|c| lookup.key(&c.icon))
            .or_else(|| lookup.key("minecraft:book"));
        for entry in list {
            let title = if entry.title.is_empty() {
                entry.output_id.rsplit(':').next().unwrap_or(&entry.id).replace('_', " ")
            } else {
                entry.title.clone()
            };
            let mut name = title.clone();
            for line in &entry.info {
                name.push(' ');
                name.push_str(line);
            }
            let icon = entry.output.clone()
                .or_else(|| entry.slots.iter().flatten().next().cloned())
                .or_else(|| fallback.map(ItemStack::of));
            out.push(VirtualItem {
                category: category.clone(),
                entry_id: entry.id.clone(),
                name,
                title,
                icon,
                info: entry.info.clone(),
            });
        }
    }
    out
}

/// Incremented whenever addon categories/entries change, so the palette
/// republishes its search index at the right time.
static GENERATION: AtomicU64 = AtomicU64::new(1);

pub fn generation() -> u64 { GENERATION.load(Ordering::Relaxed) }
pub fn bump() { GENERATION.fetch_add(1, Ordering::Relaxed); }
