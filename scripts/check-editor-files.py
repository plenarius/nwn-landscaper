#!/usr/bin/env python3
# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Checks a packed copy of the editor (.github/workflows/release.yml): every file its pages name, every relative
# import in its scripts and every picture its styles name must be in the package. One left out stops the editor while it
# starts (0.7.0 to 0.7.2 shipped without try/). So must the showcase (scripts/pack-showcase.sh): its list and each still and
# area it names.
#
# Usage: scripts/check-editor-files.py WEB_DIR
import json
import os
import re
import sys

root = sys.argv[1]
missing = []
imports = re.compile(r"""(?:\bfrom\s*|\bimport\s*\(\s*)['"](\.{1,2}/[^'"]+)['"]""")
page_refs = re.compile(r"""\b(?:src|href)="(?![a-z]+:|#|/)([^"?#]+)""")
style_refs = re.compile(r"""\burl\(\s*['"]?(?![a-z]+:|#|/)([^'")?#]+)""")


def need(base, ref, by):
    path = os.path.join(base, ref, "index.html" if ref.endswith("/") else "")
    if not os.path.isfile(os.path.normpath(path)):
        missing.append(f"{by}: {ref}")


# (look.html: the 3D view alone, which the MCP server draws its pictures with; world.html: the World map)
for page in ("index.html", "look.html", "world.html"):
    with open(os.path.join(root, page), encoding="utf-8") as f:
        for ref in page_refs.findall(f.read()):
            need(root, ref, page)
for d, _, files in os.walk(root):
    for name in files:
        if name.endswith(".js"):
            path = os.path.join(d, name)
            with open(path, encoding="utf-8") as f:
                for ref in imports.findall(f.read()):
                    need(d, ref, os.path.relpath(path, root))
        elif name.endswith(".css"):
            path = os.path.join(d, name)
            with open(path, encoding="utf-8") as f:
                for ref in style_refs.findall(f.read()):
                    need(d, ref, os.path.relpath(path, root))
showcase = os.path.join(root, "showcase")
if not os.path.isfile(os.path.join(showcase, "index.json")):
    missing.append("showcase/index.json (scripts/pack-showcase.sh)")
else:
    with open(os.path.join(showcase, "index.json"), encoding="utf-8") as f:
        for entry in json.load(f):
            for key in ("still", "area"):
                if entry.get(key):
                    need(showcase, entry[key], "showcase/index.json")
for m in missing:
    print(f"not in the package: {m}")
sys.exit(1 if missing else 0)
