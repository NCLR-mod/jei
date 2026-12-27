//! Vanilla's brewing recipes, for an engine build that reports none.
//!
//! Brewing is a data pack's `recipe/brewing/*.json` like any other type, so a
//! world that has them — or an engine that lists them — needs nothing here;
//! this table only stands in when `Host::recipes_of_type("minecraft:brewing")`
//! answers nothing, the way the carried index stands in for the other kinds.
//!
//! The table is written as the rules a player knows rather than the 279 files
//! vanilla ships: a base brew, one reagent per effect, redstone lengthening,
//! glowstone strengthening, the fermented spider eye corrupting, and gunpowder
//! and dragon's breath changing the container alone. Each rule is expanded into
//! the entries a page draws.
//!
//! A potion is never a plain item: the same `minecraft:potion` is 46 different
//! stacks, told apart by `potion_contents`. The stacks are therefore built
//! through the host's own result parser, which decodes that component, and
//! cached, since every rule names one of a handful of them.

use crate::index::{Cells, Entry, Lookup};
use mod_api::{ClientHost, ItemStack};
use std::collections::HashMap;

/// A potion as the stand holds it: the item, and the potion its contents name.
/// The item differs for the drinkable, splash and lingering forms.
#[derive(Clone, Copy)]
struct Potion {
    item: &'static str,
    id: &'static str,
}

const DRINK: &str = "minecraft:potion";
const SPLASH: &str = "minecraft:splash_potion";
const LINGERING: &str = "minecraft:lingering_potion";

/// Every container a stand brews into. A rule about what a reagent does to a
/// potion holds for all three, so each is written once per container.
const CONTAINERS: [&str; 3] = [DRINK, SPLASH, LINGERING];

/// One rule: what is in a bottle slot, what is in the reagent slot, and what
/// comes out.
struct Brew {
    reagent: &'static str,
    input: Potion,
    output: Potion,
}

/// An effect potion: the reagent that makes it from an awkward potion, and the
/// versions redstone and glowstone turn it into.
struct Effect {
    reagent: &'static str,
    potion: &'static str,
    long: Option<&'static str>,
    strong: Option<&'static str>,
    /// Whether the reagent in plain water makes a mundane potion. Most do; a
    /// pufferfish, golden carrot, turtle shell and phantom membrane make
    /// nothing from a water bottle, so they are the ones left out.
    mundane: bool,
}

/// Awkward plus one of these makes its potion. The same reagent in plain water
/// makes a mundane potion instead, which `entries` adds from this same list.
const EFFECTS: &[Effect] = &[
    Effect {
        reagent: "minecraft:sugar",
        potion: "swiftness",
        long: Some("long_swiftness"),
        strong: Some("strong_swiftness"),
        mundane: true,
    },
    Effect {
        reagent: "minecraft:rabbit_foot",
        potion: "leaping",
        long: Some("long_leaping"),
        strong: Some("strong_leaping"),
        mundane: true,
    },
    Effect {
        reagent: "minecraft:glistering_melon_slice",
        potion: "healing",
        long: None,
        strong: Some("strong_healing"),
        mundane: true,
    },
    Effect {
        reagent: "minecraft:spider_eye",
        potion: "poison",
        long: Some("long_poison"),
        strong: Some("strong_poison"),
        mundane: true,
    },
    Effect {
        reagent: "minecraft:pufferfish",
        potion: "water_breathing",
        long: Some("long_water_breathing"),
        strong: None,
        mundane: false,
    },
    Effect {
        reagent: "minecraft:magma_cream",
        potion: "fire_resistance",
        long: Some("long_fire_resistance"),
        strong: None,
        mundane: true,
    },
    Effect {
        reagent: "minecraft:golden_carrot",
        potion: "night_vision",
        long: Some("long_night_vision"),
        strong: None,
        mundane: false,
    },
    Effect {
        reagent: "minecraft:blaze_powder",
        potion: "strength",
        long: Some("long_strength"),
        strong: Some("strong_strength"),
        mundane: true,
    },
    Effect {
        reagent: "minecraft:ghast_tear",
        potion: "regeneration",
        long: Some("long_regeneration"),
        strong: Some("strong_regeneration"),
        mundane: true,
    },
    Effect {
        reagent: "minecraft:turtle_shell",
        potion: "turtle_master",
        long: Some("long_turtle_master"),
        strong: Some("strong_turtle_master"),
        mundane: false,
    },
    Effect {
        reagent: "minecraft:phantom_membrane",
        potion: "slow_falling",
        long: Some("long_slow_falling"),
        strong: None,
        mundane: false,
    },
    // The trial-chamber potions take no modifier at all.
    Effect {
        reagent: "minecraft:stone",
        potion: "infested",
        long: None,
        strong: None,
        mundane: true,
    },
    Effect {
        reagent: "minecraft:slime_block",
        potion: "oozing",
        long: None,
        strong: None,
        mundane: true,
    },
    Effect {
        reagent: "minecraft:cobweb",
        potion: "weaving",
        long: None,
        strong: None,
        mundane: true,
    },
    Effect {
        reagent: "minecraft:breeze_rod",
        potion: "wind_charged",
        long: None,
        strong: None,
        mundane: true,
    },
];

/// Potions that are not an effect of an awkward potion but still take a
/// modifier: what the fermenting eye makes, plus the weakness water and an eye
/// give directly.
const EXTRA: &[(&str, Option<&str>, Option<&str>)] = &[
    ("weakness", Some("long_weakness"), None),
    ("invisibility", Some("long_invisibility"), None),
    ("slowness", Some("long_slowness"), Some("strong_slowness")),
    ("harming", None, Some("strong_harming")),
];

/// The fermented spider eye's corruptions: the potion it is added to, and what
/// it becomes. A strengthened leaping or swiftness potion cannot be corrupted,
/// which is why only their plain and lengthened forms are listed.
const CORRUPT: &[(&str, &str)] = &[
    ("night_vision", "invisibility"),
    ("long_night_vision", "long_invisibility"),
    ("healing", "harming"),
    // Corrupting a strengthened or lengthened healing or poison potion gives
    // the plain harming potion, not a modified one.
    ("strong_healing", "harming"),
    ("poison", "harming"),
    ("long_poison", "harming"),
    ("strong_poison", "harming"),
    ("swiftness", "slowness"),
    ("long_swiftness", "long_slowness"),
    ("leaping", "slowness"),
    ("long_leaping", "long_slowness"),
];

/// Every potion a stand can hold. A potion the game has but no brew makes —
/// `luck` — is left out, since neither it nor its splash form can be brewed.
/// The list drives the container rules: gunpowder on each of these makes its
/// splash potion, and dragon's breath on that makes the lingering one.
const POTIONS: &[&str] = &[
    "water",
    "mundane",
    "thick",
    "awkward",
    "night_vision",
    "long_night_vision",
    "invisibility",
    "long_invisibility",
    "leaping",
    "long_leaping",
    "strong_leaping",
    "fire_resistance",
    "long_fire_resistance",
    "swiftness",
    "long_swiftness",
    "strong_swiftness",
    "slowness",
    "long_slowness",
    "strong_slowness",
    "turtle_master",
    "long_turtle_master",
    "strong_turtle_master",
    "water_breathing",
    "long_water_breathing",
    "healing",
    "strong_healing",
    "harming",
    "strong_harming",
    "poison",
    "long_poison",
    "strong_poison",
    "regeneration",
    "long_regeneration",
    "strong_regeneration",
    "strength",
    "long_strength",
    "strong_strength",
    "weakness",
    "long_weakness",
    "slow_falling",
    "long_slow_falling",
    "wind_charged",
    "weaving",
    "oozing",
    "infested",
];

/// Ticks a brew takes: twenty seconds, the same for every recipe.
const TIME: u32 = 400;

/// The brewing entries, or none when the game has no potion to show them with.
pub fn entries(host: &dyn ClientHost, lookup: &Lookup) -> Vec<Entry> {
    if lookup.key(DRINK).is_none() {
        return Vec::new();
    }
    let mut cache: HashMap<(&'static str, &'static str), ItemStack> = HashMap::new();
    let mut entries = Vec::new();
    for brew in rules() {
        let Some(reagent) = lookup.stack(brew.reagent) else {
            continue;
        };
        let Some(input) = potion(host, lookup, &mut cache, brew.input) else {
            continue;
        };
        let Some(output) = potion(host, lookup, &mut cache, brew.output) else {
            continue;
        };
        let index = entries.len();
        entries.push(Entry {
            id: format!("jei-compat:brewing/{index}"),
            cells: Cells::Brewing,
            // The stand's own frame: the reagent on top, the bottle below.
            variants: Vec::new(),
            fluids: Vec::new(),
        slots: vec![
                Some(reagent.clone()),
                Some(input.clone()),
                Some(input.clone()),
                Some(input.clone()),
            ],
            // A potion is one item for the uses lookup; the reagent is another.
            inputs: vec![brew.reagent.to_owned(), brew.input.item.to_owned()],
            output_id: brew.output.item.to_owned(),
            output: Some(output),
            time: Some(TIME),
        
            info: Vec::new(),
            title: String::new(),
});
    }
    entries
}

/// The rules, expanded from the tables above.
///
/// A stand brews all three containers: what works on a potion works on its
/// splash and lingering forms too, so every core rule is written once per
/// container. Gunpowder and dragon's breath then join them, which is what makes
/// the count the data pack's own hundreds rather than dozens.
fn rules() -> Vec<Brew> {
    let core = core_rules();
    let mut brews: Vec<Brew> =
        Vec::with_capacity(core.len() * CONTAINERS.len() + POTIONS.len() * 2);
    for item in CONTAINERS {
        for (reagent, input, output) in &core {
            brews.push(Brew {
                reagent,
                input: Potion { item, id: input },
                output: Potion { item, id: output },
            });
        }
    }
    // The container changes last: they read as the last step a player takes.
    for id in POTIONS {
        brews.push(Brew {
            reagent: "minecraft:gunpowder",
            input: Potion { item: DRINK, id },
            output: Potion { item: SPLASH, id },
        });
        brews.push(Brew {
            reagent: "minecraft:dragon_breath",
            input: Potion { item: SPLASH, id },
            output: Potion {
                item: LINGERING,
                id,
            },
        });
    }
    brews
}

/// The brews that leave the container alone: what a reagent does to the potion
/// in the bottle slot, whichever container that potion is in.
fn core_rules() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut brews: Vec<(&'static str, &'static str, &'static str)> = Vec::new();
    // Water's own four: the bases every other rule starts from.
    brews.extend([
        ("minecraft:nether_wart", "water", "awkward"),
        ("minecraft:glowstone_dust", "water", "thick"),
        ("minecraft:redstone", "water", "mundane"),
        ("minecraft:fermented_spider_eye", "water", "weakness"),
    ]);
    for effect in EFFECTS {
        // A reagent water takes makes a mundane potion; the four that cannot
        // go into a water bottle make nothing, so they skip this rule.
        if effect.mundane {
            brews.push((effect.reagent, "water", "mundane"));
        }
        brews.push((effect.reagent, "awkward", effect.potion));
    }
    // Redstone lengthens and glowstone strengthens, for every potion that
    // takes either.
    let modified = EFFECTS
        .iter()
        .map(|effect| (effect.potion, effect.long, effect.strong))
        .chain(EXTRA.iter().copied());
    for (potion, long, strong) in modified {
        if let Some(long) = long {
            brews.push(("minecraft:redstone", potion, long));
        }
        if let Some(strong) = strong {
            brews.push(("minecraft:glowstone_dust", potion, strong));
        }
    }
    for (from, to) in CORRUPT {
        brews.push(("minecraft:fermented_spider_eye", from, to));
    }
    brews
}

/// A potion stack, through the host's result parser so the `potion_contents`
/// component is decoded the way the game decodes it, and kept for the next rule
/// that names the same potion.
fn potion<'a>(
    host: &dyn ClientHost,
    lookup: &Lookup,
    cache: &mut HashMap<(&'static str, &'static str), ItemStack>,
    which: Potion,
) -> Option<ItemStack> {
    if let Some(stack) = cache.get(&(which.item, which.id)) {
        return Some(stack.clone());
    }
    if lookup.key(which.item).is_none() {
        return None;
    }
    let json = serde_json::json!({
        "id": which.item,
        "components": {
            "minecraft:potion_contents": { "potion": format!("minecraft:{}", which.id) }
        }
    });
    let text = serde_json::to_string(&json).ok()?;
    let stack = host.recipe_result(&text).ok().flatten()?;
    cache.insert((which.item, which.id), stack.clone());
    Some(stack)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rules expand to what vanilla's data pack ships: 279 files, which the
    /// engine's own `by_type["minecraft:brewing"]` reports for this version.
    /// 63 rules apply to each of the three containers, and gunpowder and dragon's
    /// breath add two per potion (45 potions brew into a splash and a lingering
    /// form; `luck` cannot be brewed at all).
    #[test]
    fn the_rules_match_the_data_packs_count() {
        let core = core_rules();
        assert_eq!(core.len(), 63, "the rules that keep the container");
        let splash = POTIONS.len() * 2;
        assert_eq!(splash, 90, "gunpowder and dragon's breath per potion");
        assert_eq!(core.len() * CONTAINERS.len() + splash, 279);
        assert_eq!(rules().len(), 279);
    }

    /// Every potion a rule names is one the game has, so a table of 45 ids with
    /// a typo cannot quietly drop a brew.
    #[test]
    fn every_potion_id_the_rules_name_is_in_the_list() {
        let potions: std::collections::HashSet<&str> = POTIONS.iter().copied().collect();
        for (_, input, output) in core_rules() {
            assert!(potions.contains(input), "{input} is not a potion");
            assert!(potions.contains(output), "{output} is not a potion");
        }
    }

    /// The four reagents a water bottle refuses make no mundane potion; the
    /// rest do.
    #[test]
    fn only_the_effect_reagents_water_takes_make_mundane_potions() {
        let mundane = core_rules()
            .into_iter()
            .filter(|(_, input, output)| *input == "water" && *output == "mundane")
            .count();
        let effects_that_take_water = EFFECTS.iter().filter(|effect| effect.mundane).count();
        // The effect reagents plus redstone itself.
        assert_eq!(mundane, effects_that_take_water + 1);
    }
}
