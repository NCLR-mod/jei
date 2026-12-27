//! General recipe transfer: fills the input slots of furnaces, smokers,
//! blast furnaces, stonecutters, smithing tables, brewing stands and modded
//! machines, with Shift filling as many complete sets as the inventory allows.

use mod_api::{ClientHost, MenuClick, MenuSlotKind, MouseButton};

use crate::index::{Cells, Entry};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Missing,
    Refused,
    NoTarget,
}

/// Transfer `entry` into the open menu's input slots. Grid recipes keep the
/// existing 3x3 grid handler in `lib.rs`.
pub fn transfer(host: &mut dyn ClientHost, entry: &Entry, shift: bool) -> Outcome {
    if entry.cells == Cells::Grid {
        return Outcome::NoTarget;
    }
    let Some(player) = host.local_player() else {
        return Outcome::NoTarget;
    };
    let Some(menu) = player.container_menu(host) else {
        return Outcome::NoTarget;
    };
    let Some(kinds) = menu.slot_kinds(host) else {
        return Outcome::Refused;
    };
    let Some(count) = menu.slot_count(host) else {
        return Outcome::Refused;
    };
    let kind = menu.kind(host).flatten().unwrap_or_default();

    // Input slots the engine classified, or workstation-layout fallbacks.
    let mut targets: Vec<usize> = kinds
        .iter()
        .enumerate()
        .filter(|(_, k)| matches!(k, MenuSlotKind::Input))
        .map(|(i, _)| i)
        .collect();
    if targets.is_empty() {
        let fallback = if kind.contains("furnace") || kind.contains("smoker") || kind.contains("stonecutter") {
            vec![0]
        } else if kind.contains("smithing") {
            vec![0, 1, 2]
        } else if kind.contains("brewing") {
            vec![0, 1, 2, 3]
        } else {
            Vec::new()
        };
        targets = fallback.into_iter().filter(|&i| i < count).collect();
    }
    if targets.is_empty() {
        return Outcome::NoTarget;
    }

    // Each target slot accepts one ingredient from the recipe, in order.
    let wanted: Vec<Vec<String>> = targets
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let mut ids = Vec::new();
            if let Some(cell) = entry.variants.get(i) {
                ids.extend(cell.iter().cloned());
            }
            if let Some(Some(stack)) = entry.slots.get(i) {
                let id = stack.item().id(host).to_owned();
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            if ids.is_empty() && let Some(id) = entry.inputs.get(i) {
                ids.push(id.clone());
            }
            ids
        })
        .collect();
    if wanted.iter().all(|w| w.is_empty()) {
        return Outcome::NoTarget;
    }

    let player_slots: Vec<usize> = kinds
        .iter()
        .enumerate()
        .filter(|(_, k)| matches!(k, MenuSlotKind::Player(i) if *i < 36))
        .map(|(i, _)| i)
        .collect();
    let sets = if shift { 8 } else { 1 };
    let mut placed_any = false;

    for _ in 0..sets {
        let mut progressed = false;
        for (target, accepts) in targets.iter().zip(wanted.iter()) {
            if accepts.is_empty() {
                continue;
            }
            // Skip slots already holding an accepted ingredient.
            if let Some(Some(stack)) = menu.slot(host, *target)
                && accepts.iter().any(|id| id.as_str() == stack.item().id(host))
            {
                continue;
            }
            let Some(src) = player_slots.iter().copied().find(|&slot| {
                menu.slot(host, slot)
                    .flatten()
                    .is_some_and(|stack| accepts.iter().any(|id| id.as_str() == stack.item().id(host)))
            }) else {
                continue;
            };
            let clicks = [
                MenuClick::Pickup { slot: Some(src), button: MouseButton::Left },
                MenuClick::Pickup { slot: Some(*target), button: MouseButton::Left },
            ];
            if !menu.click(host, &clicks) {
                return Outcome::Refused;
            }
            progressed = true;
            placed_any = true;
        }
        if !progressed {
            break;
        }
    }
    if placed_any {
        Outcome::Done
    } else {
        Outcome::Missing
    }
}
