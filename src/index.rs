//! The recipe index: every recipe of the kinds a viewer shows, flattened into
//! entries a page can draw, and looked up by the item they make or take.
//!
//! The engine hands a mod typed `Recipe` values (`Host::recipes_of_type`); this
//! module turns them into one shape the page draws: a grid of ghost stacks, an
//! output, and the ids that make the recipe, for the "uses" side of the lookup.
//!
//! Vanilla types arrive fully typed. A mod's own type arrives with its typed
//! fields empty and only its file's JSON, so this module also reads a recipe
//! file itself — result, ingredients, shaped pattern and cooking time — for
//! every type the engine does not type. That is what makes a viewer built for
//! vanilla keep showing a mod's recipes without a line of code per mod.
//!
//! The kinds are the engine's, not the file serializers': vanilla reports one
//! `minecraft:crafting` for every `crafting_*` file and one
//! `minecraft:smithing` for every `smithing_*` file. A recipe the game parses
//! by rule (the special crafting ones, stonecutting, smithing) carries it in
//! `Recipe::rule` rather than in `ingredients`/`results`, so the roles and the
//! station's own slot order come from there.
use mod_api::{ClientHost, Ingredient, ItemKey, ItemStack, Recipe, RecipeRule, RecipeTemplate};
use std::collections::HashMap;

/// The recipe kinds every world has, in tab order. These are the *kinds* the
/// engine reports, not the file serializers: every `minecraft:crafting_*` file
/// (shaped, shapeless, dye, transmute, the special ones) is one
/// `minecraft:crafting` recipe, and every `minecraft:smithing_*` file is one
/// `minecraft:smithing` recipe. Asking for a serializer name instead answers
/// nothing, which is why a viewer that asks for `minecraft:crafting_shaped`
/// sees no recipes at all.
pub const KINDS: &[&str] = &[
    "minecraft:crafting",
    "minecraft:smelting",
    "minecraft:blasting",
    "minecraft:smoking",
    "minecraft:campfire_cooking",
    "minecraft:stonecutting",
    "minecraft:smithing",
    "minecraft:brewing",
];

/// Mod recipe kinds to ask for even when nothing declared them: Farmer's
/// Delight's cooking pot and cutting board. An unregistered or unused kind
/// returns no recipes, so asking is free; a future Farmer's Delight that
/// registers them (or any fork that does) shows up without a new build.
pub const KNOWN_MOD_KINDS: &[&str] = &["farmersdelight:cooking", "farmersdelight:cutting"];

/// How an entry's slots are laid out on the page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cells {
    /// A crafting grid: nine cells, row-major.
    Grid,
    /// One input slot, as cooking and stonecutting have.
    One,
    /// Three inputs in a row, as smithing has.
    Three,
    /// A brewing stand: the reagent above, three bottle slots below it, as the
    /// stand's own screen has them.
    Brewing,
}

/// One recipe, ready to draw.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The recipe's id, for the recipe book (the "+" button).
    pub id: String,
    pub cells: Cells,
    /// `Grid`: nine, `One`: one, `Three`: three, `Brewing`: four (the reagent
    /// and three bottles).
    pub slots: Vec<Option<ItemStack>>,
    /// Fluid ids for slots that call for a fluid stack, drawn with
    /// `DrawContext::fluid` rather than as a bucket.
    pub fluids: Vec<Option<String>>,
    /// Every id this slot accepts, in display order. A tag ingredient such as
    /// `#minecraft:planks` carries all its members here, so the page can cycle
    /// through them like upstream JEI's `RecipeSlot` + `CycleTicker`.
    pub variants: Vec<Vec<String>>,
    /// Every item id the recipe takes, for the uses lookup.
    pub inputs: Vec<String>,
    /// What it makes, and that item's id.
    pub output: Option<ItemStack>,
    pub output_id: String,
    /// Ticks a cooking recipe takes.
    pub time: Option<u32>,
    /// Extra info lines for addon-supplied pages (JER ores/drops, JEA
    /// advancements, categories registered by other mods). Empty for recipes.
    pub info: Vec<String>,
    /// Searchable display title for addon pages, empty for recipes.
    pub title: String,
}

/// Item ids of the current registry, resolved to keys once per load.
#[derive(Default, Clone)]
pub struct Lookup {
    map: HashMap<String, ItemKey>,
}

impl Lookup {
    /// Every id in the registry at once. The mod builds its own a few keys a
    /// tick (`State::advance_build`) so one call stays short.
    #[allow(dead_code)]
    pub fn build(host: &dyn ClientHost) -> Self {
        let mut map = HashMap::new();
        for key in host.item_keys() {
            map.insert(key.id(host), key);
        }
        Self { map }
    }

    pub fn insert(&mut self, id: String, key: ItemKey) {
        self.map.insert(id, key);
    }

    pub fn ids(&self) -> impl Iterator<Item = &String> {
        self.map.keys()
    }

    pub fn key(&self, id: &str) -> Option<ItemKey> {
        self.map.get(id).copied()
    }

    /// A display stack of `id`, or none for an item the game does not have.
    pub fn stack(&self, id: &str) -> Option<ItemStack> {
        self.key(id).map(ItemStack::of)
    }
}

/// The first item an ingredient shows, as its id: its display order first, then
/// any member.
pub fn ingredient_id(ingredient: &Ingredient) -> Option<String> {
    ingredient
        .order
        .first()
        .cloned()
        .or_else(|| ingredient.items.iter().next().cloned())
}

fn push_ingredient_ids(ingredient: &Ingredient, into: &mut Vec<String>) {
    if ingredient.order.is_empty() {
        into.extend(ingredient.items.iter().cloned());
    } else {
        into.extend(ingredient.order.iter().cloned());
    }
    if let Some((_, children)) = &ingredient.children {
        for child in children {
            push_ingredient_ids(child, into);
        }
    }
}

/// A recipe file's parts, read from its JSON, for a type the engine leaves
/// untyped.
struct Parts {
    ingredients: Vec<Ingredient>,
    results: Vec<ItemStack>,
    time: Option<u32>,
    /// The shaped grid, when the file has a pattern.
    pattern: Option<Vec<Option<ItemStack>>>,
    /// Fluid id per slot, aligned with `ingredients` / `pattern`.
    slot_fluids: Vec<Option<String>>,
}

pub fn one(host: &dyn ClientHost, lookup: &Lookup, recipe: &Recipe, kind: &str) -> Option<Entry> {
    let typed = !recipe.ingredients.is_empty() || !recipe.results.is_empty();
    let mut parts = Parts {
        ingredients: recipe.ingredients.clone(),
        results: recipe.results.clone(),
        time: recipe.cooking_time,
        pattern: None,
        slot_fluids: Vec::new(),
    };
    if !typed {
        parts = json_parts(host, lookup, recipe);
    }
    // A recipe the game parses by rule (the special crafting ones, smithing,
    // stonecutting) names its slots and output there, not in its typed parts:
    // a dye recipe has no `ingredients` list, only a target and a dye.
    let rule = recipe
        .rule
        .as_ref()
        .and_then(|rule| rule_parts(lookup, rule));
    if let Some(rule) = &rule {
        if parts.ingredients.is_empty() {
            parts.ingredients = rule.ingredients.clone();
        }
        if parts.results.is_empty()
            && let Some(output) = rule.output.clone()
        {
            parts.results.push(output);
        }
    }

    let output = parts.results.first().cloned();
    let output_id = output
        .as_ref()
        .map(|stack| stack.item().id(host))
        .unwrap_or_default();

    let mut inputs = Vec::new();
    for ingredient in &parts.ingredients {
        push_ingredient_ids(ingredient, &mut inputs);
    }
    // Tags can name hundreds of items; the uses lookup only needs a sample,
    // and every id kept here is memory the wasm group must have.
    inputs.truncate(128);

    let (cells, mut slots) = if let Some(grid) = parts.pattern {
        (Cells::Grid, grid)
    } else if let Some(layout) = rule.as_ref().and_then(|rule| rule.layout.clone()) {
        // The rule names its own slots: three for smithing, one for a cut.
        layout
    } else {
        match kind {
            "minecraft:crafting" => {
                let grid = crafting_grid(host, lookup, recipe);
                (Cells::Grid, grid)
            }
            // Smithing is one kind in this engine (`minecraft:smithing`), and
            // its slots are the table's own order: template, base, addition.
            // A slot the file leaves out stays empty.
            k if k.contains("smithing") => {
                let mut slots = Vec::new();
                for ingredient in parts.ingredients.iter().take(3) {
                    slots.push(ingredient_id(ingredient).and_then(|id| lookup.stack(&id)));
                }
                while slots.len() < 3 {
                    slots.push(None);
                }
                (Cells::Three, slots)
            }
            k if is_single_input(k) => {
                let slot = parts
                    .ingredients
                    .first()
                    .and_then(ingredient_id)
                    .and_then(|id| lookup.stack(&id));
                (Cells::One, vec![slot])
            }
            // A brewing stand: the reagent in its top slot, the potion in the
            // bottle slots below it. The stand brews all three at once, so the
            // one potion a file names fills all three, as the stand does.
            k if k.ends_with(":brewing") => {
                let mut slots = vec![None; 4];
                let reagent = parts
                    .ingredients
                    .first()
                    .and_then(ingredient_id)
                    .and_then(|id| lookup.stack(&id));
                slots[0] = reagent;
                if let Some(potion) = parts
                    .ingredients
                    .get(1)
                    .and_then(ingredient_id)
                    .and_then(|id| lookup.stack(&id))
                {
                    for slot in slots.iter_mut().skip(1) {
                        *slot = Some(potion.clone());
                    }
                }
                (Cells::Brewing, slots)
            }
            _ => {
                if parts.ingredients.len() > 1 {
                    // A mod's own station, such as a cooking pot: its
                    // ingredients in the grid, in the order the file lists.
                    let mut slots: Vec<Option<ItemStack>> = (0..9)
                        .map(|index| {
                            parts
                                .ingredients
                                .get(index)
                                .and_then(ingredient_id)
                                .and_then(|id| lookup.stack(&id))
                        })
                        .collect();
                    if slots.iter().all(Option::is_none) {
                        slots = vec![None];
                    }
                    (Cells::Grid, slots)
                } else {
                    let slot = parts
                        .ingredients
                        .first()
                        .and_then(ingredient_id)
                        .and_then(|id| lookup.stack(&id));
                    (Cells::One, vec![slot])
                }
            }
        }
    };

    let variants = recipe_variants(host, lookup, recipe, &parts.ingredients, cells, &slots);
    // The engine's own fluid-slot resolver handles fluid tags and custom
    // serializers; the JSON parsing above stays as a fallback.
    if parts.slot_fluids.is_empty()
        && let Ok(json) = serde_json::to_string(&*recipe.json)
    {
        for (slot, candidates) in host.recipe_fluids(&json).into_iter().enumerate() {
            let fluid = candidates.into_iter().next();
            if slot < slots.len() {
                if slots[slot].is_none() {
                    slots[slot] = fluid.as_deref().and_then(|id| host.fluid_bucket(id))
                        .map(|bucket| ItemStack::of(bucket));
                }
                parts.slot_fluids.push(fluid);
            }
        }
    }
    let mut fluids = vec![None; slots.len()];
    for (slot, fluid) in parts.slot_fluids.iter().enumerate() {
        if let Some(fluid) = fluid {
            if slot < fluids.len() {
                fluids[slot] = Some(fluid.clone());
            } else if let Some(free) = fluids.iter_mut().find(|cell| cell.is_none()) {
                *free = Some(fluid.clone());
            }
        }
    }
    Some(Entry {
        id: recipe.id.clone(),
        cells,
        slots,
        fluids,
        variants,
        inputs,
        output,
        output_id,
        time: parts.time,
        info: Vec::new(),
        title: String::new(),
    })
}

/// The candidate ids for each displayed slot, in the order the engine's
/// ingredient lists them. Tag ingredients arrive with every member expanded,
/// which is what lets a single recipe page show oak, spruce, ... planks in
/// turn instead of one hardcoded first member.
fn recipe_variants(
    host: &dyn ClientHost,
    lookup: &Lookup,
    recipe: &Recipe,
    ingredients: &[Ingredient],
    cells: Cells,
    slots: &[Option<ItemStack>],
) -> Vec<Vec<String>> {
    let mut pool: Vec<Vec<String>> = Vec::new();
    for ingredient in ingredients {
        let mut ids = Vec::new();
        push_ingredient_ids(ingredient, &mut ids);
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| lookup.key(id).is_some())
            .collect();
        if !ids.is_empty() {
            pool.push(ids);
        }
    }
    // Shaped recipes read their keys from the recipe's JSON, not from typed
    // ingredients: resolve each pattern letter to its own candidate list.
    if pool.is_empty() && cells == Cells::Grid {
        let json = &recipe.json;
        if let (Some(pattern), Some(key)) = (
            json.get("pattern").and_then(|v| v.as_array()),
            json.get("key"),
        ) {
            let mut grid: Vec<Vec<String>> = vec![Vec::new(); 9];
            for (row, line) in pattern.iter().enumerate().take(3) {
                for (column, letter) in line.as_str().unwrap_or("").chars().enumerate().take(3) {
                    if let Some(entry) = key.get(letter.to_string())
                        && let Some(ingredient) = ingredient_of(host, entry)
                    {
                        let mut ids = Vec::new();
                        push_ingredient_ids(&ingredient, &mut ids);
                        grid[row * 3 + column] = ids
                            .into_iter()
                            .filter(|id| lookup.key(id).is_some())
                            .collect();
                    }
                }
            }
            if grid.iter().any(|ids| !ids.is_empty()) {
                return grid;
            }
        }
    }
    slots
        .iter()
        .map(|slot| {
            let Some(id) = slot.as_ref().map(|stack| stack.item().id(host)) else {
                return Vec::new();
            };
            if pool.len() == 1 {
                return pool[0].clone();
            }
            pool.iter()
                .find(|ids| ids.contains(&id))
                .cloned()
                .unwrap_or_else(|| vec![id])
        })
        .collect()
}

/// Whether a kind takes one input slot: the cooking types and stonecutting, and
/// a mod's own kinds whose name reads as a single-input station.
fn is_single_input(kind: &str) -> bool {
    kind.ends_with(":smelting")
        || kind.ends_with(":blasting")
        || kind.ends_with(":smoking")
        || kind.ends_with(":campfire_cooking")
        || kind.ends_with(":stonecutting")
        || kind.ends_with(":cutting")
}

/// What a parsed rule says a page should show: the ingredients it takes, the
/// output when the rule fixes one, and the cells laid out as its station has
/// them. A rule whose output depends on the grid (a dyed colour, a copied
/// banner) names only its template's item, which is what a ghost slot shows.
struct RuleParts {
    ingredients: Vec<Ingredient>,
    output: Option<ItemStack>,
    layout: Option<(Cells, Vec<Option<ItemStack>>)>,
}

/// The slots and output of a recipe the game parses by rule.
fn rule_parts(lookup: &Lookup, rule: &RecipeRule) -> Option<RuleParts> {
    let stack =
        |ingredient: &Ingredient| ingredient_id(ingredient).and_then(|id| lookup.stack(&id));
    let shown = |template: &RecipeTemplate| {
        template
            .item
            .as_deref()
            .and_then(|id| lookup.stack(id))
            .map(|base| ItemStack::new(base.item(), template.count).unwrap_or(base))
    };
    let parts = match rule {
        // A cut: one input, one fixed result.
        RecipeRule::Stonecutting { input, result } => RuleParts {
            ingredients: vec![input.clone()],
            output: Some(result.clone()),
            layout: Some((Cells::One, vec![stack(input)])),
        },
        // Three slots in the smithing table's own order: template, base,
        // addition. A slot the file leaves out stays empty.
        RecipeRule::SmithingTransform {
            template,
            base,
            addition,
            result,
        } => RuleParts {
            ingredients: [template.as_ref(), Some(base), addition.as_ref()]
                .into_iter()
                .flatten()
                .cloned()
                .collect(),
            output: shown(result),
            layout: Some((
                Cells::Three,
                vec![
                    template.as_ref().and_then(stack),
                    stack(base),
                    addition.as_ref().and_then(stack),
                ],
            )),
        },
        // A trim keeps the base item and only changes its pattern: the base is
        // what it makes, so the page shows the base as the output.
        RecipeRule::SmithingTrim {
            template,
            base,
            addition,
            ..
        } => RuleParts {
            ingredients: vec![template.clone(), base.clone(), addition.clone()],
            output: stack(base),
            layout: Some((
                Cells::Three,
                vec![stack(template), stack(base), stack(addition)],
            )),
        },
        // The special crafting rules: their grid is the recipe's own shape, so
        // the roles go in the first cells in the order a player lays them out.
        RecipeRule::BannerDuplicate { banner, result } => RuleParts {
            ingredients: vec![banner.clone()],
            output: shown(result),
            layout: Some((Cells::Grid, grid_of(&[stack(banner)]))),
        },
        RecipeRule::ShieldDecoration {
            banner,
            target,
            result,
        } => RuleParts {
            ingredients: vec![banner.clone(), target.clone()],
            output: shown(result),
            layout: Some((Cells::Grid, grid_of(&[stack(banner), stack(target)]))),
        },
        RecipeRule::Transmute {
            input,
            material,
            min,
            result,
            ..
        } => {
            // One input and between `min` and `max` materials: the page shows
            // the fewest it takes, which is what a player needs to see.
            let mut cells = vec![stack(input)];
            cells.extend(std::iter::repeat_n(stack(material), (*min).min(8)));
            RuleParts {
                ingredients: vec![input.clone(), material.clone()],
                output: shown(result),
                layout: Some((Cells::Grid, grid_of(&cells))),
            }
        }
        RecipeRule::Dye {
            target,
            dye,
            result,
        } => RuleParts {
            ingredients: vec![target.clone(), dye.clone()],
            output: shown(result),
            layout: Some((Cells::Grid, grid_of(&[stack(target), stack(dye)]))),
        },
        RecipeRule::Imbue {
            source,
            material,
            result,
        } => RuleParts {
            ingredients: vec![source.clone(), material.clone()],
            output: shown(result),
            layout: Some((Cells::Grid, grid_of(&[stack(source), stack(material)]))),
        },
        RecipeRule::BookCloning {
            source,
            material,
            result,
            ..
        } => RuleParts {
            ingredients: vec![source.clone(), material.clone()],
            output: shown(result),
            layout: Some((Cells::Grid, grid_of(&[stack(source), stack(material)]))),
        },
        RecipeRule::FireworkRocket {
            shell,
            fuel,
            star,
            result,
        } => RuleParts {
            ingredients: vec![shell.clone(), fuel.clone(), star.clone()],
            output: shown(result),
            layout: Some((
                Cells::Grid,
                grid_of(&[stack(shell), stack(fuel), stack(star)]),
            )),
        },
        RecipeRule::FireworkStar {
            dye,
            fuel,
            trail,
            twinkle,
            shapes,
            result,
        } => {
            let mut ingredients = vec![dye.clone(), fuel.clone(), trail.clone(), twinkle.clone()];
            ingredients.extend(shapes.iter().map(|shape| shape.ingredient.clone()));
            RuleParts {
                ingredients,
                output: shown(result),
                layout: Some((
                    Cells::Grid,
                    grid_of(&[stack(dye), stack(fuel), stack(trail), stack(twinkle)]),
                )),
            }
        }
        RecipeRule::FireworkStarFade {
            dye,
            target,
            result,
        } => RuleParts {
            ingredients: vec![dye.clone(), target.clone()],
            output: shown(result),
            layout: Some((Cells::Grid, grid_of(&[stack(dye), stack(target)]))),
        },
        RecipeRule::MapExtending {
            map,
            material,
            result,
        } => RuleParts {
            ingredients: vec![map.clone(), material.clone()],
            output: shown(result),
            layout: Some((Cells::Grid, grid_of(&[stack(map), stack(material)]))),
        },
        RecipeRule::DecoratedPot {
            back,
            left,
            right,
            front,
            result,
        } => RuleParts {
            ingredients: vec![back.clone(), left.clone(), right.clone(), front.clone()],
            output: shown(result),
            layout: Some((
                Cells::Grid,
                grid_of(&[stack(back), stack(left), stack(right), stack(front)]),
            )),
        },
        // Nothing to show: a repair keeps the item it takes.
        RecipeRule::RepairItem => return None,
        _ => return None,
    };
    Some(parts)
}

/// Nine cells with `slots` in the first free ones, for a rule whose station has
/// no fixed pattern of its own.
fn grid_of(slots: &[Option<ItemStack>]) -> Vec<Option<ItemStack>> {
    let mut cells = slots.to_vec();
    cells.resize(9, None);
    cells
}

/// The typed parts of a recipe the engine left untyped, from its file.
/// Record every `#tag` named in a recipe file so `#planks` search can resolve
/// it against the host's tag registry.
fn note_tags_from(value: &serde_json::Value) {
    match value {
        serde_json::Value::String(text) if text.starts_with('#') && text.len() > 1 => {
            crate::search::note_tag(&text[1..]);
        }
        serde_json::Value::Array(items) => {
            for item in items {
                note_tags_from(item);
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values() {
                note_tags_from(item);
            }
        }
        _ => {}
    }
}

/// The fluid id named by a recipe JSON value, if any.
fn fluid_id(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Object(map) => map
            .get("fluid")
            .or_else(|| map.get("tag"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim_start_matches('#').to_owned()),
        serde_json::Value::String(text)
            if text.starts_with("fluid:") || text.starts_with("#fluid:") =>
        {
            Some(text.trim_start_matches('#').trim_start_matches("fluid:").to_owned())
        }
        _ => None,
    }
}

/// A fluid ingredient or result, shown as the bucket the game fills from it.
/// The engine does not publish fluid recipe ingredients to mods, but it does
/// expose `fluid_bucket` and custom recipe files carry their raw JSON here.
fn fluid_stack(host: &dyn ClientHost, value: &serde_json::Value) -> Option<ItemStack> {
    let fluid = fluid_id(value)?;
    crate::search::note_namespace(&fluid);
    let bucket = host.fluid_bucket(&fluid)?;
    crate::search::note_namespace(&bucket.id(host));
    Some(ItemStack::of(bucket))
}

fn json_parts(host: &dyn ClientHost, lookup: &Lookup, recipe: &Recipe) -> Parts {
    let json = &recipe.json;
    note_tags_from(json);

    let mut parts = Parts {
        ingredients: Vec::new(),
        results: Vec::new(),
        time: cooking_time(json),
        pattern: None,
        slot_fluids: Vec::new(),
    };

    // Results: `result` (one stack object or item id), `results` (an array),
    // then `output` for the ports that name it that way.
    if let Some(result) = json.get("result")
        && let Some(stack) = stack_of(host, result)
    {
        parts.results.push(stack);
    }
    if let Some(array) = json.get("results").and_then(|value| value.as_array()) {
        for value in array {
            if let Some(stack) = stack_of(host, value) {
                parts.results.push(stack);
            }
        }
    }
    if let Some(array) = json.get("outputs").and_then(|value| value.as_array()) {
        for value in array {
            if let Some(stack) = stack_of(host, value) {
                parts.results.push(stack);
            }
        }
    }
    if parts.results.is_empty() {
        for key in ["output", "fluid_output", "fluidOutput", "itemOutput", "item_outputs"] {
            if let Some(result) = json.get(key)
                && let Some(stack) = stack_of(host, result)
            {
                parts.results.push(stack);
                break;
            }
        }
    }

    // A shaped file: its key and pattern place the ingredients.
    if let (Some(pattern), Some(key)) = (json.get("pattern"), json.get("key")) {
        let mut grid: Vec<Option<ItemStack>> = vec![None; 9];
        let mut seen: Vec<Ingredient> = Vec::new();
        for (row, line) in pattern
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row.as_str())
            .enumerate()
            .take(3)
        {
            for (column, letter) in line.chars().enumerate().take(3) {
                if letter == ' ' {
                    continue;
                }
                let letter = letter.to_string();
                let Some(entry) = key.get(letter.as_str()) else {
                    continue;
                };
                grid[row * 3 + column] = key_stack(host, lookup, entry);
                parts.slot_fluids.push(fluid_id(entry));
                if let Some(ingredient) = ingredient_of(host, entry) {
                    seen.push(ingredient);
                }
            }
        }
        parts.pattern = Some(grid);
        if parts.ingredients.is_empty() {
            parts.ingredients = seen;
        }
        return parts;
    }

    // Ingredient lists: NeoForge's `ingredients`, vanilla's `ingredient`, then
    // the smithing slots by name. A mod's own file may nest one list of lists.
    let mut ingredients = Vec::new();
    let mut slot_fluids: Vec<Option<String>> = Vec::new();
    // Mod-defined serializers name their input lists many ways; check them in
    // order, stopping at the first one that yields ingredients.
    for field in [
        "ingredients", "inputs", "itemInputs", "inputItems", "inputFluids",
        "fluidInputs", "items", "fluid", "ingredient", "input",
    ] {
        let values: Vec<&serde_json::Value> = match json.get(field) {
            Some(serde_json::Value::Array(items)) => items.iter().collect(),
            Some(value) => vec![value],
            None => continue,
        };
        for value in values {
            let before = ingredients.len();
            push_json_ingredient(host, value, &mut ingredients);
            if ingredients.len() > before {
                slot_fluids.push(fluid_id(value));
            }
        }
        if !ingredients.is_empty() {
            break;
        }
    }
    if ingredients.is_empty() {
        for slot in ["template", "base", "addition", "reagent"] {
            if let Some(value) = json.get(slot)
                && let Some(ingredient) = ingredient_of(host, value)
            {
                ingredients.push(ingredient);
                slot_fluids.push(fluid_id(value));
            }
        }
    }
    parts.ingredients = ingredients;
    parts.slot_fluids = slot_fluids;
    parts
}

fn cooking_time(json: &serde_json::Value) -> Option<u32> {
    for key in ["cookingtime", "cooking_time", "time", "cookTime"] {
        if let Some(value) = json.get(key).and_then(|value| value.as_u64()) {
            return Some(value.min(u64::from(u32::MAX)) as u32);
        }
    }
    None
}

/// One ingredient value of a file, as the host parses it, accepted in the
/// shapes mods write: a string, an array of them, a `{"item"}`/`{"tag"}`
/// object, or a list of any of those.
fn push_json_ingredient(
    host: &dyn ClientHost,
    value: &serde_json::Value,
    into: &mut Vec<Ingredient>,
) {
    if let Some(array) = value.as_array() {
        for item in array {
            push_json_ingredient(host, item, into);
        }
        return;
    }
    if let Some(ingredient) = ingredient_of(host, value) {
        into.push(ingredient);
    }
}

/// An ingredient value through the host's parser. `{"item": ...}` and
/// `{"tag": ...}` objects are unwrapped to the string forms the parser reads;
/// an `item` that is a list (a brewing potion's, for one) keeps all of its
/// ids rather than the first, since the page may show any of them.
fn ingredient_of(host: &dyn ClientHost, value: &serde_json::Value) -> Option<Ingredient> {
    let text = match value {
        serde_json::Value::String(id) => serde_json::Value::String(id.clone()),
        serde_json::Value::Object(map) => {
            if let Some(item) = map.get("item") {
                item.clone()
            } else if let Some(tag) = map.get("tag").and_then(|value| value.as_str()) {
                serde_json::Value::String(format!("#{tag}"))
            } else {
                value.clone()
            }
        }
        other => other.clone(),
    };
    let text = serde_json::to_string(&text).ok()?;
    ingredient_of_text(host, &text, value)
}

fn ingredient_of_text(
    host: &dyn ClientHost,
    text: &str,
    original: &serde_json::Value,
) -> Option<Ingredient> {
    if let Some(stack) = fluid_stack(host, original) {
        let id = stack.item().id(host);
        let mut items = std::collections::HashSet::new();
        items.insert(id.clone());
        return Some(Ingredient {
            items,
            order: vec![id],
            custom: None,
            children: None,
            rule: None,
            display: None,
        });
    }
    host.recipe_ingredient(text).ok().flatten()
}

/// A result value as a stack: `{"id", "count"}`, a bare item id, or a typed
/// stack through the host's parser.
fn stack_of(host: &dyn ClientHost, value: &serde_json::Value) -> Option<ItemStack> {
    if let Some(stack) = fluid_stack(host, value) {
        return Some(stack);
    }
    let normalized = match value {
        serde_json::Value::String(id) => serde_json::json!({ "id": id }),
        serde_json::Value::Object(_) => value.clone(),
        _ => return None,
    };
    if let Ok(text) = serde_json::to_string(&normalized)
        && let Ok(Some(stack)) = host.recipe_result(&text)
    {
        return Some(stack);
    }
    // A file that gives the id directly without an object.
    value.as_str().and_then(|id| {
        let json = serde_json::json!({ "id": id });
        serde_json::to_string(&json)
            .ok()
            .and_then(|text| host.recipe_result(&text).ok().flatten())
    })
}

/// A crafting recipe's nine cells: its pattern and key when it has one, its
/// ingredient list in order when it is shapeless.
fn crafting_grid(
    host: &dyn ClientHost,
    lookup: &Lookup,
    recipe: &Recipe,
) -> Vec<Option<ItemStack>> {
    let mut cells: Vec<Option<ItemStack>> = vec![None; 9];
    let json = &recipe.json;

    let pattern: Vec<&str> = json
        .get("pattern")
        .and_then(|value| value.as_array())
        .map(|rows| rows.iter().filter_map(|row| row.as_str()).collect())
        .unwrap_or_default();
    let key = json.get("key");

    if !pattern.is_empty() && key.is_some() {
        for (row, line) in pattern.iter().enumerate().take(3) {
            for (column, letter) in line.chars().enumerate().take(3) {
                if letter == ' ' {
                    continue;
                }
                let letter = letter.to_string();
                let Some(entry) = key.and_then(|key| key.get(letter.as_str())) else {
                    continue;
                };
                cells[row * 3 + column] = key_stack(host, lookup, entry);
            }
        }
        return cells;
    }

    // Shapeless: its ingredients in order, in the first free cells.
    for (index, ingredient) in recipe.ingredients.iter().enumerate().take(9) {
        cells[index] = ingredient_id(ingredient).and_then(|id| lookup.stack(&id));
    }
    cells
}

/// A recipe key entry as the stack it shows: a plain item id without asking the
/// host, a tag through the host's parser, and an array by its first item.
fn key_stack(
    host: &dyn ClientHost,
    lookup: &Lookup,
    entry: &serde_json::Value,
) -> Option<ItemStack> {
    let qualify = |id: &str| -> String {
        if id.contains(':') {
            id.to_owned()
        } else {
            format!("minecraft:{id}")
        }
    };
    if let Some(stack) = fluid_stack(host, entry) {
        return Some(stack);
    }
    match entry {
        serde_json::Value::String(id) if !id.starts_with('#') => lookup.stack(&qualify(id)),
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str())
            .find(|id| !id.starts_with('#'))
            .and_then(|id| lookup.stack(&qualify(id)))
            .or_else(|| tag_stack(host, lookup, entry)),
        serde_json::Value::Object(map) => map
            .get("item")
            .and_then(|value| value.as_str())
            .and_then(|id| lookup.stack(&qualify(id)))
            .or_else(|| tag_stack(host, lookup, entry)),
        _ => tag_stack(host, lookup, entry),
    }
}

/// A tag entry, or an array of tags, through the host's ingredient parser.
fn tag_stack(
    host: &dyn ClientHost,
    lookup: &Lookup,
    entry: &serde_json::Value,
) -> Option<ItemStack> {
    ingredient_of(host, entry)
        .and_then(|ingredient| ingredient_id(&ingredient))
        .and_then(|id| lookup.stack(&id))
}
