#!/usr/bin/env python3
"""Append Twilight Forest + ProjectE (equivalent) recipe fallback rows to index.tsv.

The JEI port parses `index.tsv` when the engine's recipe service has no data for
a kind. Each line is TAB-separated:
  kind \t id \t cells \t time \t slots \t inputs \t output \t count
Cells is `one` (single ingredient), `three` (three inputs), `grid` (3x3), or
`brewing`. Existing rows win on duplicate (kind, id); new rows are appended and
the whole file is sorted by (kind, id).
"""
import glob
import json
import os
import re
from collections import Counter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
INDEX = os.path.join(ROOT, "index.tsv")
SRC_INDEX = os.path.join(ROOT, "src", "index.tsv")
MODS = os.path.dirname(ROOT)

TIME = {
    "minecraft:smelting": "200",
    "minecraft:blasting": "100",
    "minecraft:smoking": "100",
    "minecraft:campfire_cooking": "600",
}


def item_id(value):
    """Resolve a vanilla ingredient (string, object or list) to one item id."""
    if isinstance(value, str):
        return None if value.startswith("#") else value
    if isinstance(value, dict):
        if "item" in value:
            return value["item"]
        if "id" in value:
            return value["id"]
    return None


def ingredient_ids(value):
    if isinstance(value, list):
        return [x for x in (item_id(v) for v in value) if x]
    one = item_id(value)
    return [one] if one else []


def result_of(data):
    r = data.get("result")
    if isinstance(r, str):
        return r, 1
    if isinstance(r, dict):
        ident = item_id(r) or r.get("id")
        if isinstance(ident, str) and not ident.startswith("#"):
            count = r.get("count", 1)
            return ident, count if isinstance(count, int) and count > 0 else 1
    return None, 1


def shaped_slots(data):
    pattern = data.get("pattern") or []
    key = data.get("key") or {}
    cells = []
    for row in pattern[:3]:
        for ch in row[:3]:
            spec = key.get(ch)
            ids = ingredient_ids(spec) if spec else []
            cells.append(ids[0] if ids else "")
    while len(cells) < 9:
        cells.append("")
    return cells


def shapeless_slots(data):
    ids = ingredient_ids(data.get("ingredients") or [])
    return (ids + [""] * 9)[:9]


def row_for(kind, ident, data):
    r_id, count = result_of(data)
    if not r_id:
        return None
    if kind in ("minecraft:crafting_shaped", "minecraft:crafting_shapeless", "minecraft:crafting_dye"):
        cells = shaped_slots(data) if kind == "minecraft:crafting_shaped" else shapeless_slots(data)
        inputs = []
        for c in cells:
            if c and c not in inputs:
                inputs.append(c)
        return [kind, ident, "grid", "", ",".join(cells), ",".join(inputs), r_id, str(count)]
    if kind in TIME or kind == "minecraft:stonecutting":
        ids = ingredient_ids(data.get("ingredient"))
        if not ids:
            return None
        one = ids[0]
        return [kind, ident, "one", TIME.get(kind, ""), one, one, r_id, str(count)]
    if kind.startswith("minecraft:smithing"):
        base = data.get("base") or data.get("template") or data.get("ingredients") or []
        ids = ingredient_ids(base)[:3]
        additions = ingredient_ids(data.get("addition"))
        ids = (ids + additions)[:3]
        if not ids:
            return None
        while len(ids) < 3:
            ids.append("")
        inputs = ",".join(x for x in ids if x)
        return [kind, ident, "three", "", ",".join(ids), inputs, r_id, str(count)]
    # Custom TF / equivalent serializers: best effort on the common input fields.
    ids = ingredient_ids(data.get("ingredients") or data.get("input") or data.get("ingredient"))
    if not ids:
        return None
    cells = (ids + [""] * 9)[:9]
    inputs = ",".join(dict.fromkeys(ids))
    return [kind, ident, "grid", "", ",".join(cells), inputs, r_id, str(count)]


def expand_single_input_variants(rows):
    """Add `|`-separated slot alternatives for single-ingredient recipes.

    The original export wrote every tag member into the `inputs` column but
    only the first member into `slots`. For a recipe whose filled slots all use
    the same id (sticks, smelting, stonecutting, ...), that `inputs` list is
    exactly the tag's member list, so the page can cycle through them.
    """
    out = []
    for row in rows:
        if len(row) >= 8 and row[2] in ("grid", "one", "three"):
            slots = row[4].split(",")
            filled = [s for s in slots if s]
            inputs = [s for s in row[5].split(",") if s]
            if len(inputs) > 1 and filled and len(set(filled)) == 1 and set(filled).issubset(inputs):
                first = filled[0]
                alternatives = "|".join([first] + [x for x in inputs if x != first])
                row[4] = ",".join(alternatives if s else "" for s in slots)
        out.append(row)
    return out


# ---------------------------------------------------------------------------
# Full tag-aware export for IC2, The Sift and Teyvat Equipment.
# ---------------------------------------------------------------------------
HOME111 = os.path.dirname(os.path.dirname(MODS))

# Vanilla tags are not stored as JSON files in the mod sources; these member
# lists cover the tags used by IC2/Sift recipes. Unknown ids are dropped by
# the JEI lookup when the fallback rows are loaded, so erring on the side of
# including a wood variant is harmless.
_WOODS = [
    "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove",
    "cherry", "pale_oak", "bamboo", "crimson", "warped",
]
_COLORS = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink",
    "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black",
]
VANILLA_TAGS = {
    "minecraft:planks": [f"minecraft:{w}_planks" for w in _WOODS],
    "minecraft:logs": [
        mid
        for w in _WOODS if w != "bamboo"
        for mid in (
            f"minecraft:{w}_log", f"minecraft:{w}_wood",
            f"minecraft:stripped_{w}_log", f"minecraft:stripped_{w}_wood",
        )
    ] + ["minecraft:bamboo_block", "minecraft:stripped_bamboo_block"],
    "minecraft:logs_that_burn": [
        mid
        for w in ("oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "pale_oak")
        for mid in (
            f"minecraft:{w}_log", f"minecraft:{w}_wood",
            f"minecraft:stripped_{w}_log", f"minecraft:stripped_{w}_wood",
        )
    ],
    "minecraft:leaves": [f"minecraft:{w}_leaves" for w in ("oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "pale_oak")],
    "minecraft:saplings": [f"minecraft:{w}_sapling" for w in ("oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "pale_oak")],
    "minecraft:trapdoors": [f"minecraft:{w}_trapdoor" for w in _WOODS],
    "minecraft:wool": [f"minecraft:{c}_wool" for c in _COLORS],
    "minecraft:wool_carpets": [f"minecraft:{c}_carpet" for c in _COLORS],
    "minecraft:candles": ["minecraft:candle"] + [f"minecraft:{c}_candle" for c in _COLORS],
    "minecraft:wart_blocks": ["minecraft:nether_wart_block", "minecraft:warped_wart_block"],
    "minecraft:copper_ores": ["minecraft:copper_ore", "minecraft:deepslate_copper_ore"],
    "minecraft:iron_ores": ["minecraft:iron_ore", "minecraft:deepslate_iron_ore"],
    "minecraft:gold_ores": ["minecraft:gold_ore", "minecraft:deepslate_gold_ore", "minecraft:nether_gold_ore"],
}
for _wood in ("oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "pale_oak"):
    VANILLA_TAGS[f"minecraft:{_wood}_logs"] = [
        f"minecraft:{_wood}_log", f"minecraft:{_wood}_wood",
        f"minecraft:stripped_{_wood}_log", f"minecraft:stripped_{_wood}_wood",
    ]
for _stem in ("crimson", "warped"):
    VANILLA_TAGS[f"minecraft:{_stem}_stems"] = [
        f"minecraft:{_stem}_stem", f"minecraft:{_stem}_hyphae",
        f"minecraft:stripped_{_stem}_stem", f"minecraft:stripped_{_stem}_hyphae",
    ]

# Tags with no values in the ported data but an obvious ingot equivalent.
TAG_FALLBACK = {
    "c:plutonium_ingots": ["ic2:plutonium"],
}


def load_item_tags(roots):
    raw = {}
    for root in roots:
        pattern = os.path.join(root, "**", "tags", "item", "**", "*.json")
        for path in sorted(glob.glob(pattern, recursive=True)):
            norm = path.replace(os.sep, "/")
            marker = "/tags/item/"
            pos = norm.rfind(marker)
            if pos < 0:
                continue
            ns = norm[:pos].rsplit("/", 1)[-1]
            rel = norm[pos + len(marker):-5]
            key = ns + ":" + rel
            try:
                data = json.load(open(path, encoding="utf-8"))
            except Exception:
                continue
            values = []
            for value in data.get("values", []):
                if isinstance(value, str):
                    values.append(value)
                elif isinstance(value, dict) and isinstance(value.get("id"), str):
                    values.append(value["id"])
            if data.get("replace"):
                raw[key] = values
            else:
                raw.setdefault(key, []).extend(values)
    return raw


def _dedupe(values):
    out = []
    for value in values:
        if value and value not in out:
            out.append(value)
    return out


def resolve_tag(tag, raw, cache=None, stack=None):
    if cache is None:
        cache = {}
    if stack is None:
        stack = set()
    if tag in cache:
        return cache[tag]
    if tag in stack:
        return []
    stack.add(tag)
    out = list(VANILLA_TAGS.get(tag, []))
    for value in raw.get(tag, []):
        if isinstance(value, str) and value.startswith("#"):
            out.extend(resolve_tag(value[1:], raw, cache, stack))
        elif isinstance(value, str):
            out.append(value)
    out = _dedupe(out)
    if not out:
        out = list(TAG_FALLBACK.get(tag, []))
    cache[tag] = out
    stack.discard(tag)
    return out


def fluid_bucket(fluid):
    if fluid == "minecraft:water":
        return ["minecraft:water_bucket"]
    if fluid == "minecraft:lava":
        return ["minecraft:lava_bucket"]
    ns, _, path = fluid.partition(":")
    if not path:
        ns, path = "minecraft", ns
    return [f"{ns}:{path}_bucket"]


def ingredient_variants(value, tags):
    """All concrete item ids one ingredient can stand for, in display order."""
    if isinstance(value, str):
        if value.startswith("#"):
            return resolve_tag(value[1:], tags)
        return [value]
    if isinstance(value, dict):
        if "tag" in value and isinstance(value["tag"], str):
            return resolve_tag(value["tag"].lstrip("#"), tags)
        if "fluid" in value and isinstance(value["fluid"], str):
            return fluid_bucket(value["fluid"])
        if "item" in value:
            return ingredient_variants(value["item"], tags)
        if "id" in value:
            return ingredient_variants(value["id"], tags)
    if isinstance(value, list):
        out = []
        for item in value:
            out.extend(ingredient_variants(item, tags))
        return _dedupe(out)
    return []


def _variants_cell(value, tags):
    return "|".join(ingredient_variants(value, tags))


def _row_from_slots(kind, ident, cells, time, slot_values, tags, out_id, count):
    slots = [_variants_cell(value, tags) for value in slot_values]
    want = 1 if cells == "one" else 3 if cells == "three" else 9
    slots = (slots + [""] * want)[:want]
    inputs = []
    for value in slot_values:
        inputs.extend(ingredient_variants(value, tags))
    return [kind, ident, cells, time, ",".join(slots), ",".join(_dedupe(inputs)), out_id, str(count)]


def row_for_full(kind, ident, data, tags):
    r_id, count = result_of(data)
    if not r_id or isinstance(kind, type(None)):
        return None
    if kind in ("minecraft:crafting_shaped", "minecraft:crafting_shapeless", "minecraft:crafting_dye"):
        if kind == "minecraft:crafting_shaped":
            pattern = data.get("pattern") or []
            key = data.get("key") or {}
            slot_values = []
            for row in pattern[:3]:
                for ch in row[:3]:
                    slot_values.append(key.get(ch) if ch != " " else None)
            while len(slot_values) < 9:
                slot_values.append(None)
            slot_values = slot_values[:9]
        else:
            slot_values = list(data.get("ingredients") or [])
        return _row_from_slots(kind, ident, "grid", "", slot_values, tags, r_id, count)
    if kind in TIME or kind == "minecraft:stonecutting":
        return _row_from_slots(
            kind, ident, "one", TIME.get(kind, ""),
            [data.get("ingredient")], tags, r_id, count,
        )
    if kind.startswith("minecraft:smithing"):
        return _row_from_slots(
            kind, ident, "three", "",
            [data.get("template"), data.get("base"), data.get("addition")],
            tags, r_id, count,
        )
    return None


def add_recipe_folder(existing, added, label, base, ns, tags):
    if not os.path.isdir(base):
        return
    for path in sorted(glob.glob(os.path.join(base, "**", "*.json"), recursive=True)):
        rel = os.path.relpath(path, base)
        ident = ns + ":" + rel[:-5].replace(os.sep, "/")
        try:
            data = json.load(open(path, encoding="utf-8"))
        except Exception:
            continue
        kind = data.get("type")
        if not isinstance(kind, str):
            continue
        fields = row_for_full(kind, ident, data, tags)
        if not fields:
            continue
        key = (fields[0], fields[1])
        if key in existing:
            continue
        existing[key] = fields
        added[label] += 1


MACHINE_CATEGORIES = [
    "macerator", "compressor", "extractor", "centrifuge", "block_cutter",
    "metal_former_rolling", "metal_former_extruding", "metal_former_cutting",
    "ore_washer", "blast_furnace", "canner", "furnace", "matter_fabricator",
]


def add_ic2_machine_recipes(existing, added, tags):
    path = os.path.join(HOME111, "ic2", "src", "machine_recipes.rs")
    if not os.path.isfile(path):
        return
    ing_re = re.compile(r'Ing \{ id: "([^"]+)", tag: (true|false), count: (\d+) \}')
    out_re = re.compile(r'Out \{ id: "([^"]+)", count: (\d+), weight: (\d+) \}')
    line_re = re.compile(
        r'Recipe \{ category: (\d+), inputs: &\[(.*?)\], outputs: &\[(.*?)\], '
        r'weighted: (?:true|false), time: (\d+), eu: (\d+), req: (\d+) \},'
    )
    with open(path, encoding="utf-8") as f:
        for index, line in enumerate(f):
            match = line_re.search(line)
            if not match:
                continue
            cat = int(match.group(1))
            if not 0 <= cat < len(MACHINE_CATEGORIES):
                continue
            inputs = [(iid, tag == "true", int(cnt)) for iid, tag, cnt in ing_re.findall(match.group(2))]
            outputs = [(oid, int(cnt)) for oid, cnt, _w in out_re.findall(match.group(3))]
            if not inputs or not outputs:
                continue
            cat_name = MACHINE_CATEGORIES[cat]
            kind = "ic2:" + cat_name
            slot_values = []
            for iid, is_tag, _cnt in inputs:
                # Machine tables store tags without the leading '#'.
                slot_values.append({"tag": iid} if is_tag else iid)
            cells = "one" if len(slot_values) == 1 else "three"
            for out_index, (oid, count) in enumerate(outputs):
                ident = f"ic2:{cat_name}_machine_{index}"
                if len(outputs) > 1:
                    ident += f"_{out_index}"
                fields = _row_from_slots(kind, ident, cells, str(match.group(4)), slot_values, tags, oid, count)
                key = (fields[0], fields[1])
                if key in existing:
                    continue
                existing[key] = fields
                added["ic2_machine"] += 1


def add_teyvat_dynamic_recipes(existing, added):
    source = os.path.join(HOME111, "teyvat-equipment", "src", "main", "resources", "data", "teyvat_equipment")
    weapons = []
    for path in sorted(glob.glob(os.path.join(source, "weapon_definitions", "*.json"))):
        if os.path.basename(path) == "index.json":
            continue
        try:
            data = json.load(open(path, encoding="utf-8"))
        except Exception:
            continue
        weapons.append("teyvat_equipment:" + os.path.splitext(os.path.basename(path))[0])
    if not weapons:
        index_path = os.path.join(source, "weapon_definitions", "index.json")
        try:
            weapons = ["teyvat_equipment:" + w for w in json.load(open(index_path, encoding="utf-8"))]
        except Exception:
            weapons = []
    materials = [
        "minecraft:copper_ingot", "minecraft:amethyst_shard", "minecraft:iron_ingot",
        "minecraft:gold_ingot", "minecraft:diamond",
    ]
    for weapon in weapons:
        weapon_name = weapon.split(":", 1)[1]
        enh_id = f"teyvat_equipment:enhancement/{weapon_name}"
        fields = [
            "teyvat_equipment:enhancement", enh_id, "three", "",
            f",{weapon},{'|'.join(materials)}",
            ",".join([weapon] + materials), weapon, "1",
        ]
        key = (fields[0], fields[1])
        if key not in existing:
            existing[key] = fields
            added["teyvat_equipment"] += 1
        ref_id = f"teyvat_equipment:refinement/{weapon_name}"
        fields = [
            "teyvat_equipment:refinement", ref_id, "three", "",
            f",{weapon},{weapon}", weapon, weapon, "1",
        ]
        key = (fields[0], fields[1])
        if key not in existing:
            existing[key] = fields
            added["teyvat_equipment"] += 1


def main():
    existing = {}
    order = []
    with open(INDEX, encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\n")
            if not line:
                continue
            fields = line.split("\t")
            if len(fields) < 8:
                continue
            key = (fields[0], fields[1])
            if key not in existing:
                existing[key] = fields
                order.append(key)

    added = Counter()
    for mod in ("twilightforest", "projecte"):
        base = os.path.join(MODS, "equivalent" if mod == "projecte" else mod, "data", mod, "recipe")
        for path in sorted(glob.glob(os.path.join(base, "**", "*.json"), recursive=True)):
            rel = os.path.relpath(path, base)
            ident = mod + ":" + rel[:-5].replace(os.sep, "/")
            try:
                data = json.load(open(path, encoding="utf-8"))
            except Exception:
                continue
            kind = data.get("type")
            if not isinstance(kind, str):
                continue
            fields = row_for(kind, ident, data)
            if not fields:
                continue
            key = (fields[0], fields[1])
            if key in existing:
                continue
            existing[key] = fields
            added[mod] += 1

    tag_roots = [
        os.path.join(HOME111, "ic2", "data"),
        os.path.join(HOME111, "thesift", "data"),
        os.path.join(HOME111, "teyvat-equipment", "src", "main", "resources", "data"),
        os.path.join(HOME111, "teyvat-equipment-horizon", "data"),
    ]
    tags = load_item_tags(tag_roots)

    add_recipe_folder(existing, added, "ic2", os.path.join(HOME111, "ic2", "data", "ic2", "recipe"), "ic2", tags)
    add_recipe_folder(existing, added, "the_sift", os.path.join(HOME111, "thesift", "data", "the_sift", "recipe"), "the_sift", tags)
    add_recipe_folder(
        existing, added, "teyvat_equipment",
        os.path.join(HOME111, "teyvat-equipment", "src", "main", "resources", "data", "teyvat_equipment", "recipe"),
        "teyvat_equipment", tags,
    )
    add_ic2_machine_recipes(existing, added, tags)
    add_teyvat_dynamic_recipes(existing, added)

    rows = expand_single_input_variants([existing[key] for key in sorted(existing)])
    text = "\n".join("\t".join(row) for row in rows) + "\n"
    for target in (INDEX, SRC_INDEX):
        with open(target, "w", encoding="utf-8") as f:
            f.write(text)
    print("total rows:", len(rows), "added:", dict(added))


if __name__ == "__main__":
    main()
