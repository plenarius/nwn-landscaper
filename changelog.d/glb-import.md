<!-- markdownlint-disable-file MD041 -->
- **An area from a 3D model.** `landscaper import glb MODEL.glb NAME` and the engine's `POST /api/import/glb` (then
  `/confirm`) turn an AI-made diorama GLB into an area: its top surface as the heights (trees and roofs taken off, light
  smoothing), its colours in up to 8 groups each painted with the nearest library texture, the model from above and from two
  low angles as references, and the band past the edge grown from the edge. Models up to 512 MB; Meshy's dioramas of 2 to
  7.5 M triangles import in under 2 seconds. The features it shows (roads, lakes, rivers, tree patches, buildings) are written as `NAME.features.json`
  for the editor to draw. See [An area from a 3D model](../docs/handbook/model.md).
