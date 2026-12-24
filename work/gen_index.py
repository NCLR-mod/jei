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

    rows = expand_single_input_variants([existing[key] for key in sorted(existing)])
    text = "\n".join("\t".join(row) for row in rows) + "\n"
    for target in (INDEX, SRC_INDEX):
        with open(target, "w", encoding="utf-8") as f:
            f.write(text)
    print("total rows:", len(rows), "added:", dict(added))


if __name__ == "__main__":
    main()
