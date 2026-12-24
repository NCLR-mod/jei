#!/usr/bin/env python3
"""Generate src/pinyin_data.rs from mozillazg/pinyin-data's pinyin.txt.

The table holds tone-stripped Mandarin readings for the CJK Unified Ideographs
block (U+4E00..=U+9FFF), indexed by code point minus 0x4E00. Multiple readings
are separated by '/', in the upstream file's order, so a search can match any
reading of a polyphonic character such as 长 (zhang/chang) or 石 (shi/dan).
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "src", "pinyin_data.rs")
SOURCE = sys.argv[1] if len(sys.argv) > 1 else "/tmp/pinyin.txt"

TONE = str.maketrans(
    "āáǎàēéěèīíǐìōóǒòūúǔùǖǘǚǜü",
    "aaaaeeeeiiiioooouuuuvvvvv",
)
START, END = 0x4E00, 0x9FFF
readings = {}

with open(SOURCE, encoding="utf-8") as f:
    for line in f:
        m = re.match(r"U\+([0-9A-Fa-f]{4,6}):\s*([^\s#]+)", line)
        if not m:
            continue
        cp = int(m.group(1), 16)
        if not (START <= cp <= END):
            continue
        plain = []
        for syllable in m.group(2).lower().split(","):
            s = syllable.translate(TONE)
            if s and s not in plain:
                plain.append(s)
        if plain:
            readings[cp] = "/".join(plain)

entries = [readings.get(cp, "") for cp in range(START, END + 1)]
with open(OUT, "w", encoding="utf-8") as f:
    f.write("//! Tone-stripped Mandarin readings for U+4E00..=U+9FFF, generated\n")
    f.write("//! by work/gen_pinyin.py from mozillazg/pinyin-data 0.16.2. Multiple\n")
    f.write("//! readings are separated by '/'; empty entries have no reading.\n")
    f.write(f"pub const PINYIN: &[&str] = &[\n")
    for i in range(0, len(entries), 8):
        f.write("    " + ", ".join(f'"{e}"' for e in entries[i:i + 8]) + ",\n")
    f.write("];\n")

print(f"pinyin entries: {len(entries)}, with readings: {sum(bool(e) for e in entries)}")
