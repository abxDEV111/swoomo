#!/usr/bin/env python3
"""Prints the licence texts of every Rust package inside Swoomo's programs.
Equal texts appear once, under all the packages that use them. Fails if a
package brings no text and none is known for it.

Usage: scripts/licences.py > file        (needs cargo)"""
import json, pathlib, subprocess, sys

PROGRAMS = {"swoomo-cli", "swoomo-desktop", "swoomo-input"}
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform=x86_64-unknown-linux-gnu"]))
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
todo = [i for i, p in packages.items() if p["name"] in PROGRAMS]
seen = set()
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    # Test and build tools do not end up in the programs.
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

texts, without = {}, []
for i in seen:
    p = packages[i]
    if p["source"] is None:
        continue  # our own
    root = pathlib.Path(p["manifest_path"]).parent
    name = f'{p["name"]} {p["version"]}'
    found = [f for f in sorted(root.iterdir()) if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT", "UNLICENSE"))]
    found += [f for d in ("LICENSES", "licenses") if (root / d).is_dir() for f in sorted((root / d).iterdir()) if f.is_file()]
    if p.get("license_file") and (root / p["license_file"]).resolve() not in [f.resolve() for f in found]:
        found.append(root / p["license_file"])
    # Code and typefaces of others inside a package.
    inside = [f for f in root.rglob("*") if f.is_file() and f.parent != root and f not in found
              and (f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "README.IJG")) or p["name"] == "epaint_default_fonts" and f.suffix == ".txt")]
    found += sorted(inside)
    for f in found:
        texts.setdefault(f.read_text(errors="replace").strip(), set()).add(name)
    if not found:
        without.append((name, p["license"], p["repository"], ", ".join(p["authors"])))

print("These Rust packages are part of Swoomo's programs, under the licences below.")
for name, licence, home, who in sorted(without):
    where = "Its text is Swoomo's own licence, in the file `copyright` beside this one" if licence == "AGPL-3.0-or-later" else "The texts of these licences are below"
    print(f"\n{name}: {licence}. {who or 'Its authors'}. {home or ''}\nIt brings no text of its own. {where}.")
for text, names in sorted(texts.items(), key=lambda t: sorted(t[1])):
    print("\n" + "=" * 78 + "\n" + ", ".join(sorted(names)) + "\n" + "=" * 78 + "\n\n" + text)
everything = "\n".join([*texts, pathlib.Path("LICENSE").read_text()])
marks = {"AGPL-3.0-or-later": "GNU AFFERO GENERAL PUBLIC LICENSE", "MIT": "Permission is hereby granted, free of charge", "Apache-2.0": "Apache License", "BSD-3-Clause": "Redistribution and use in source and binary forms", "BSD-2-Clause": "Redistribution and use in source and binary forms", "Zlib": "This software is provided 'as-is'", "MPL-2.0": "Mozilla Public License", "BSL-1.0": "Boost Software License", "Unlicense": "This is free and unencumbered software", "ISC": "Permission to use, copy, modify, and"}
for name, licence, *_ in without:
    if not any(marks.get(l.strip("() "), "\0") in everything for l in (licence or "").replace("/", " OR ").replace(" AND ", " OR ").split(" OR ")):
        sys.exit(f"no licence text for {name}: {licence}")
print(f"{len(seen)} packages, {len(texts)} texts, {len(without)} without their own", file=sys.stderr)
