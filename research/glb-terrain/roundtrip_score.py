# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
"""Scores a round trip: the area area_to_glb.py started from against what glb_to_area.py made of its GLB.

    python roundtrip_score.py ORIGINAL.json IMPORTED_SEMANTIC.json IMPORTED_NEAREST.json IMPORTED_CLUSTER.json
"""
import base64, json, sys
import numpy as np
sys.path.insert(0, __file__.rsplit("/", 1)[0])
from area_to_glb import water_mask

CAT = {}
for t in json.load(open(__file__.rsplit("/", 3)[0] + "/src/starter_textures.json"))["textures"]:
    CAT[t["id"]] = t["category"]
GROUP = {"Grass": "green", "Earth": "bare", "Sand": "bare", "Rock": "rock", "Snow": "rock"}
SEM = {"grassBright": "green", "grassMeadow": "green", "grassForest": "green", "rockGrey": "rock", "gravelPebbles": "bare", "dirt": "bare"}

def load(p):
    a = json.load(open(p))
    n, m = a["tiles"] * 16 + 1, a["tilesY"] * 16 + 1
    h = np.frombuffer(base64.b64decode(a["heights"]), "<f4").reshape(m, n).astype(float)
    mat = np.frombuffer(base64.b64decode(a["materials"]), np.uint8).reshape(m, n)
    return a, h, np.array(a["palette"])[mat]

o, ho, to = load(sys.argv[1])
s, hs, ts = load(sys.argv[2])
_, _, tn = load(sys.argv[3])
_, _, tc = load(sys.argv[4])
wet, _ = water_mask(ho, o.get("water") or [])
dry = ~wet
d = (hs - hs[dry].mean()) - (ho - ho[dry].mean())
out = {
    "height_rmse_m": float(np.sqrt((d[dry] ** 2).mean())),
    "height_p95_abs_m": float(np.percentile(np.abs(d[dry]), 95)),
    "height_max_abs_m": float(np.abs(d[dry]).max()),
    "relief_original_m": float(np.ptp(ho)),
    "nearest_exact_texture_share": float((tn == to)[dry].mean()),
    "nearest_same_group_share": float((np.vectorize(lambda t: GROUP[CAT[t]])(tn) == np.vectorize(lambda t: GROUP[CAT[t]])(to))[dry].mean()),
    "semantic_same_group_share": float((np.vectorize(lambda t: SEM.get(t, "?"))(ts) == np.vectorize(lambda t: GROUP[CAT[t]])(to))[dry].mean()),
    "original_group_shares": {g: float((np.vectorize(lambda t: GROUP[CAT[t]])(to) == g)[dry].mean()) for g in ("green", "bare", "rock")},
    "cluster_exact_texture_share": float((tc == to)[dry].mean()),
    "cluster_same_group_share": float((np.vectorize(lambda t: GROUP[CAT[t]])(tc) == np.vectorize(lambda t: GROUP[CAT[t]])(to))[dry].mean()),
    "trees_original": sum("tree" in x["model"].lower() for x in o["objects"]),
    "trees_imported": len(s["objects"]),
}
print(json.dumps(out, indent=1))
