# GLB terrain diorama → Landscaper area (spike)

Exploration code, Python + one Node script; not wired into the engine. Report: what works, what doesn't, the plan for a real
`landscaper import glb` (kept with the run's pictures, outside the repository).

- `glb_ground.py`: reads a GLB's textured mesh and takes its top surface onto a grid, the highest hit per grid point (a z-buffer
  over the triangles, the same answer as a ray cast straight down): height, base colour through the UVs, the hit triangle's
  normal. 2 M triangles onto 1025² in about 6 s.
- `glb_to_area.py MODEL.glb OUT --tiles 16 --name NAME [--paint semantic|nearest] [--exaggerate 1] [--margin 0.01]`: scales
  the footprint to the tiles asked for (height at the same scale, times `--exaggerate`), takes off what stands on the ground (a
  grey opening the size of a tree), classifies each point (colour, slope, local colour variation, height above the ground),
  paints, places trees in tree patches, lists buildings, finds road and river centre lines, writes the editor's area file
  (`NAME.json`, as Download area saves it) and `NAME.features.json`.
- `apply_features.mjs WEB AREA FEATURES OUT [--no-draw]`: joins the area on a running engine through the editor's MCP code
  (nwn-landscaper-web `mcp/`, run from there for its node_modules), draws the roads and streams with `draw_road` and
  `draw_stream`, then saves `view_map` and `look_around` pictures and the drawn area.
- `render_source.py`: Blender renders of the GLB from the same cameras, for side by sides.

Python needs numpy, scipy, pillow, pygltflib, scikit-image, scikit-learn (a uv venv).
