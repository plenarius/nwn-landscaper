# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
# Spike: the source GLB rendered from the cameras apply_features.mjs uses (area metres mapped back to model units), for
# side-by-side pictures. blender -b --python render_source.py -- MODEL.glb STATS.json OUT_DIR
import json, math, sys
import bpy
from mathutils import Vector

glb, stats_path, out = sys.argv[sys.argv.index("--") + 1 :]
st = json.load(open(stats_path))
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=glb)
lo, hi = st["model_bounds"]
mpu = st["metres_per_unit"]
size = max(hi[0] - lo[0], hi[1] - lo[1])
m = 0.01
x0, y0 = lo[0] + m * size, lo[1] + m * size
side = st["area_side_m"]
sc = bpy.context.scene
sc.render.engine = "CYCLES"
sc.cycles.device = "CPU"
sc.cycles.samples = 24
sc.render.resolution_x, sc.render.resolution_y = 1280, 800
world = bpy.data.worlds.new("w"); sc.world = world; world.use_nodes = True
world.node_tree.nodes["Background"].inputs[0].default_value = (0.75, 0.82, 0.9, 1)
world.node_tree.nodes["Background"].inputs[1].default_value = 0.6
sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN")); sc.collection.objects.link(sun)
sun.data.energy = 3.5; sun.rotation_euler = (math.radians(50), 0, math.radians(135))
cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam")); sc.collection.objects.link(cam); sc.camera = cam
deps = bpy.context.evaluated_depsgraph_get()
def ground(xm, ym):
    p = Vector((x0 + xm / mpu, y0 + ym / mpu, 10.0))
    hit, loc, *_ = sc.ray_cast(deps, p, Vector((0, 0, -1)))
    return loc.z if hit else 0.0
shots = [((0.5, 0.0035), (0.5, 0.6), 0.45), ((0.0035, 0.0035), (0.6, 0.6), 0.3), ((0.4, 0.22), (0.36, 0.6), 12 / side), ((0.55, 0.75), (0.9, 0.85), 1.7 / side)]
for k, ((fx, fy), (tx, ty), hh) in enumerate(shots):
    fxm, fym, txm, tym = fx * side, fy * side, tx * side, ty * side
    cz = ground(fxm, fym) + hh * side / mpu
    tz = ground(txm, tym) + 1.2 / mpu
    c = Vector((x0 + fxm / mpu, y0 + fym / mpu, cz)); t = Vector((x0 + txm / mpu, y0 + tym / mpu, tz))
    cam.location = c
    cam.rotation_euler = (t - c).to_track_quat("-Z", "Y").to_euler()
    cam.data.sensor_fit = "VERTICAL"; cam.data.angle = math.radians(60); cam.data.clip_start = 0.001
    sc.render.filepath = f"{out}/source_look_{k}.png"
    bpy.ops.render.render(write_still=True)
