//! Runtime translations for JEI's own labels, settings and key bindings.
//! Registered once on the client so the text follows the selected language.
use mod_api::ClientHost;
use std::sync::atomic::{AtomicBool, Ordering};

const EN: &[(&str, &str)] = &[
    ("jei.gui.recipes", "Recipes"),
    ("jei.gui.uses", "Uses"),
    ("jei.gui.search", "Search"),
    ("jei.gui.search_hint", "Search items"),
    ("jei.gui.catalyst", "Workstation: %s"),
    ("jei.gui.variant", "Switch workstation (%s/%s)"),
    ("jei.gui.alternatives", "  (%s ingredient variants)"),
    ("jei.setting.cheat_mode", "Cheat mode"),
    ("jei.setting.tooltips", "Tooltips"),
    ("jei.setting.centred_search", "Centred search"),
    ("jei.setting.recipe_cycling", "Cycle recipe ingredients"),
    ("jei.setting.tooltip_lines", "Item ID / mod lines"),
    ("jei.setting.pinyin_search", "Pinyin search"),
    ("jei.setting.search_highlight", "Search syntax highlight"),
    ("jei.setting.show_catalyst", "Show workstation / catalyst"),
    ("jei.setting.gui_scale", "Recipe panel scale"),
    ("key.jei.controls.recipes", "Show recipes"),
    ("key.jei.controls.uses", "Show uses"),
    ("key.jei.controls.ghost_fill", "Ghost fill"),
    ("key.jei.controls.pause_cycling", "Pause recipe cycling"),
];

const ZH_CN: &[(&str, &str)] = &[
    ("jei.gui.recipes", "配方"),
    ("jei.gui.uses", "用途"),
    ("jei.gui.search", "搜索"),
    ("jei.gui.search_hint", "搜索物品"),
    ("jei.gui.catalyst", "工作站: %s"),
    ("jei.gui.variant", "切换工作站 (%s/%s)"),
    ("jei.gui.alternatives", "  (%s 种原料轮换)"),
    ("jei.setting.cheat_mode", "作弊模式"),
    ("jei.setting.tooltips", "显示提示"),
    ("jei.setting.centred_search", "居中搜索框"),
    ("jei.setting.recipe_cycling", "轮换配方原料"),
    ("jei.setting.tooltip_lines", "显示物品 ID / 模组"),
    ("jei.setting.pinyin_search", "拼音搜索"),
    ("jei.setting.search_highlight", "搜索语法高亮"),
    ("jei.setting.show_catalyst", "显示工作站 / 催化剂"),
    ("jei.setting.gui_scale", "配方面板缩放"),
    ("key.jei.controls.recipes", "查看配方"),
    ("key.jei.controls.uses", "查看用途"),
    ("key.jei.controls.ghost_fill", "幽灵填充"),
    ("key.jei.controls.pause_cycling", "暂停原料轮换"),
];

fn pairs(entries: &[(&str, &str)]) -> Vec<(String, String)> {
    entries
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

/// Install the mod's translation entries once, on the first client tick.
pub fn apply(host: &dyn ClientHost) {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = host.set_translations("en_us", &pairs(EN));
    let _ = host.set_translations("zh_cn", &pairs(ZH_CN));
    let _ = host.set_translations("zh_tw", &pairs(ZH_CN));
}

/// Localised text for `key`, falling back to `default` when no language layer
/// has it. `%s` placeholders are substituted by the caller.
pub fn text(host: &dyn ClientHost, key: &str, default: &str) -> String {
    host.translate(key).unwrap_or_else(|| default.to_owned())
}
