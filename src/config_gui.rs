//! JEI's own configuration screen with General / Controls / Server tabs,
//! reached from `/jei config` or the wrench button. Uses the engine's mod
//! screen, `set_setting` and `set_keybind`, so changes persist immediately.

use mod_api::{ClientHost, Flow, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent, ScreenRenderPostEvent};

/// Deferred host-mutating actions, consumed on the next client tick.
pub enum Action {
    Close,
    Bind(String, String),
}

fn actions() -> &'static std::sync::Mutex<Vec<Action>> {
    static A: std::sync::OnceLock<std::sync::Mutex<Vec<Action>>> = std::sync::OnceLock::new();
    A.get_or_init(Default::default)
}

pub fn take_actions() -> Vec<Action> {
    std::mem::take(&mut *actions().lock().unwrap_or_else(|e| e.into_inner()))
}

use crate::server_recipes;

pub const SCREEN_ID: &str = "jei";

const SETTINGS: &[(&str, &str, &str)] = &[
    ("cheat_mode", "cheat_mode", "Cheat mode"),
    ("tooltips", "tooltips", "Show tooltips"),
    ("centred_search", "centred_search", "Centred search"),
    ("recipe_cycling", "recipe_cycling", "Recipe cycling"),
    ("tooltip_lines", "tooltip_lines", "Extra tooltip lines"),
    ("pinyin_search", "pinyin_search", "Pinyin search"),
    ("search_highlight", "search_highlight", "Search highlight"),
    ("show_catalyst", "show_catalyst", "Show catalyst"),
];

pub const KEYBINDS: &[(&str, &str)] = &[
    ("recipes", "Show recipes"),
    ("uses", "Show uses"),
    ("ghost_fill", "Ghost fill"),
    ("pause_cycling", "Pause cycling"),
    ("bookmark", "Bookmark item"),
    ("toggle_overlay", "Toggle overlay"),
    ("focus_search", "Focus search"),
    ("edit_mode", "Edit item list"),
];

#[derive(Default)]
pub struct GuiState {
    pub category: usize,
    pub binding: Option<usize>,
    pub size: [f32; 2],
    pub overlay_hidden: bool,
    pub active: bool,
}

fn gui_state() -> &'static std::sync::Mutex<GuiState> {
    static S: std::sync::OnceLock<std::sync::Mutex<GuiState>> = std::sync::OnceLock::new();
    S.get_or_init(Default::default)
}

pub fn is_active() -> bool {
    with_gui(|g| g.active)
}

pub fn set_active(active: bool) {
    with_gui(|g| g.active = active);
}

pub fn with_gui<R>(f: impl FnOnce(&mut GuiState) -> R) -> R {
    let mut guard = gui_state().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

fn layout(size: [f32; 2]) -> [f32; 4] {
    [size[0] * 0.12, size[1] * 0.1, size[0] * 0.76, size[1] * 0.8]
}

pub fn render(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    if host.mod_screen() != Some(SCREEN_ID) {
        return;
    }
    let size = event.draw.size();
    with_gui(|g| g.size = size);
    let [x, y, w, h] = layout(size);
    event.draw.fill([x, y, w, h], 0xF0_18_1A_20);
    event.draw.text("JEI Configuration", [x + 12.0, y + 8.0], 0xFF_FF_FF_FF, true);
    let cat = with_gui(|g| g.category);
    for (i, name) in ["General", "Controls", "Server"].iter().enumerate() {
        let tx = x + 12.0 + i as f32 * 84.0;
        event.draw.fill(
            [tx, y + 28.0, 78.0, 16.0],
            if i == cat { 0xFF_30_60_90 } else { 0xFF_28_28_30 },
        );
        event.draw.text(name, [tx + 6.0, y + 31.0], 0xFF_FF_FF_FF, true);
    }
    let mut row_y = y + 56.0;
    match cat {
        0 => {
            for (key, _label, en) in SETTINGS {
                let value = host.setting_bool(key).unwrap_or(false);
                event.draw.text(en, [x + 18.0, row_y], 0xFF_FF_FF_FF, true);
                event.draw.fill(
                    [x + w - 64.0, row_y - 2.0, 48.0, 14.0],
                    if value { 0xFF_30_80_40 } else { 0xFF_50_30_30 },
                );
                event.draw.text(if value { "ON" } else { "OFF" }, [x + w - 52.0, row_y], 0xFF_FF_FF_FF, true);
                row_y += 18.0;
            }
            let scale = host.setting_f64("gui_scale").unwrap_or(1.0);
            event.draw.text("GUI scale", [x + 18.0, row_y], 0xFF_FF_FF_FF, true);
            event.draw.text(&format!("[{scale:.2}]"), [x + w - 64.0, row_y], 0xFF_FF_DD_88, true);
            row_y += 18.0;
            let hidden = with_gui(|g| g.overlay_hidden);
            event.draw.text("Hide item list overlay", [x + 18.0, row_y], 0xFF_FF_FF_FF, true);
            event.draw.text(if hidden { "[ON]" } else { "[OFF]" }, [x + w - 64.0, row_y], 0xFF_FF_DD_88, true);
        }
        1 => {
            event.draw.text("Click a row, then press a key to rebind", [x + 18.0, row_y], 0xFF_AA_DD_FF, true);
            row_y += 20.0;
            let bindings = host.all_keybinds();
            for (i, (id, en)) in KEYBINDS.iter().enumerate() {
                let current = bindings
                    .iter()
                    .find(|b| b.owner == SCREEN_ID && b.id == *id)
                    .map(|b| b.key.clone())
                    .unwrap_or_else(|| "key.keyboard.unknown".into());
                let waiting = with_gui(|g| g.binding == Some(i));
                event.draw.fill(
                    [x + 12.0, row_y - 2.0, w - 24.0, 16.0],
                    if waiting { 0x80_FF_88_20 } else if i % 2 == 0 { 0x30_FF_FF_FF } else { 0 },
                );
                event.draw.text(en, [x + 18.0, row_y], 0xFF_FF_FF_FF, true);
                event.draw.text(
                    if waiting { "[press a key...]" } else { &current },
                    [x + w - 180.0, row_y],
                    0xFF_FF_DD_88,
                    true,
                );
                row_y += 18.0;
            }
        }
        _ => {
            let (kinds, types, bookmarks) = server_recipes::stats();
            event.draw.text(&format!("Discovered server recipe kinds: {kinds}"), [x + 18.0, row_y], 0xFF_FF_FF_FF, true);
            row_y += 20.0;
            event.draw.text(&format!("Recipe serializers seen: {types}"), [x + 18.0, row_y], 0xFF_FF_FF_FF, true);
            row_y += 20.0;
            event.draw.text(&format!("Bookmarks: {bookmarks}"), [x + 18.0, row_y], 0xFF_FF_FF_FF, true);
            row_y += 20.0;
            event.draw.text("Command: /jei config | toggle | search | bookmark | recipe | reload", [x + 18.0, row_y], 0xFF_AA_DD_FF, true);
            row_y += 20.0;
            event.draw.text("Bookmarks file: config/jei/bookmarks.ini", [x + 18.0, row_y], 0xFF_AA_DD_FF, true);
        }
    }
    event.draw.fill([x + w - 92.0, y + h - 26.0, 80.0, 18.0], 0xFF_50_50_60);
    event.draw.text("Close", [x + w - 70.0, y + h - 22.0], 0xFF_FF_FF_FF, true);
}

pub fn mouse(host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
    if host.mod_screen() != Some(SCREEN_ID) || event.button != 0 {
        return Flow::Continue;
    }
    let [x, y, w, h] = layout(with_gui(|g| g.size));
    let [cx, cy] = host.cursor();
    for i in 0..3 {
        let tx = x + 12.0 + i as f32 * 84.0;
        if cx >= tx && cx <= tx + 78.0 && cy >= y + 28.0 && cy <= y + 44.0 {
            with_gui(|g| { g.category = i; g.binding = None; });
            return Flow::Cancel;
        }
    }
    if cx >= x + w - 92.0 && cx <= x + w - 12.0 && cy >= y + h - 26.0 && cy <= y + h - 8.0 {
        with_gui(|g| g.binding = None);
        actions().lock().unwrap_or_else(|e| e.into_inner()).push(Action::Close);
        return Flow::Cancel;
    }
    let mut row_y = y + 56.0;
    match with_gui(|g| g.category) {
        0 => {
            for (key, _label, _en) in SETTINGS {
                if cy >= row_y - 2.0 && cy <= row_y + 12.0 && cx >= x + 12.0 {
                    let value = !host.setting_bool(key).unwrap_or(false);
                    host.set_setting(SCREEN_ID, key, &value.to_string());
                    return Flow::Cancel;
                }
                row_y += 18.0;
            }
            if cy >= row_y - 2.0 && cy <= row_y + 12.0 {
                let scale = host.setting_f64("gui_scale").unwrap_or(1.0);
                let next = if scale >= 1.25 { 0.75 } else { scale + 0.25 };
                host.set_setting(SCREEN_ID, "gui_scale", &next.to_string());
                return Flow::Cancel;
            }
            row_y += 18.0;
            if cy >= row_y - 2.0 && cy <= row_y + 12.0 {
                let hidden = !with_gui(|g| g.overlay_hidden);
                with_gui(|g| g.overlay_hidden = hidden);
                return Flow::Cancel;
            }
        }
        1 => {
            row_y += 20.0;
            for i in 0..KEYBINDS.len() {
                if cy >= row_y - 2.0 && cy <= row_y + 14.0 && cx >= x + 12.0 {
                    with_gui(|g| g.binding = Some(i));
                    return Flow::Cancel;
                }
                row_y += 18.0;
            }
        }
        _ => {}
    }
    Flow::Cancel
}

pub fn key(host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
    if host.mod_screen() != Some(SCREEN_ID) {
        return Flow::Continue;
    }
    let binding = with_gui(|g| g.binding);
    if let Some(index) = binding {
        with_gui(|g| g.binding = None);
        if event.key != "key.keyboard.escape" {
            let (id, _) = KEYBINDS[index];
            actions()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(Action::Bind((*id).into(), event.key.into()));
        }
        return Flow::Cancel;
    }
    if event.key == "key.keyboard.escape" {
        with_gui(|g| g.binding = None);
        actions().lock().unwrap_or_else(|e| e.into_inner()).push(Action::Close);
        return Flow::Cancel;
    }
    Flow::Continue
}
