#!/usr/bin/env python3
"""Make one labelled contact sheet per test model from a `mold gallery` run.

usage: contact_sheets.py GALLERY_DIR OUT_DIR
Needs ImageMagick (montage)."""
import json, os, subprocess, sys

KIND = {"block": "Block, flat cut", "contoured": "Block, shaped cut", "shell": "Shell",
        "multipart": "Four-part block", "openface": "Open-face", "pourbox": "Silicone pour box",
        "mother": "Silicone + mother mold"}
gal, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)
rep = json.load(open(os.path.join(gal, "report.json")))
for s in rep["samples"]:
    sid = s["id"]
    tiles = [(os.path.join(gal, sid, "analysis.png"), f"Check: {s['verdict']}")]
    cut = os.path.join(gal, sid, "cutaway.png")
    if os.path.exists(cut):
        tiles.append((cut, "Cut open: sealed hollow inside"))
    for m in [m for m in rep["molds"] if m["sample"] == sid]:
        d = os.path.join(gal, sid, m["kind"])
        if m["error"]:
            continue
        warn = " (!)" if m["warnings"] else ""
        second = "cut in half" if m["kind"] in ("openface", "pourbox") else "opened"
        for view, name in [("exploded", "parts"), ("open", second)]:
            p = os.path.join(d, view + ".png")
            if os.path.exists(p):
                tiles.append((p, f"{KIND[m['kind']]}: {name}{warn}"))
    args = ["montage"]
    for p, label in tiles:
        args += ["-label", label, p]
    title = f"{s['name']}  ({s['triangles']} triangles)  tests: {s['tests']}"
    args += ["-tile", "4x", "-geometry", "400x300+6+6", "-background", "#16181c", "-fill", "#e8e8e8",
             "-pointsize", "15", "-title", title, os.path.join(out, f"{sid}.png")]
    subprocess.run(args, check=True)
    print(os.path.join(out, f"{sid}.png"), len(tiles), "tiles")
