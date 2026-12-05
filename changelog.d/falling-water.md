- **Falling water.** Where water spills over a drop of 1 m or more into lower water, the export makes a waterfall: a curtain of
  white water tinted by the area's water colour (Atmosphere), moving down by a shader, foaming at its lip and foot, seen from
  in front and behind, thrown off the brink and resting on ledges, so a cascade of pools falls step by step. A fall drawn
  with the editor's Draw > Waterfall (`falls` in the area header: its lip, height and sound) pours over any drop. Each fall
  gets the Ambience waterfall spray at its foot and the game's `waterfallsmal` or `waterfalllarge` sound (4 m wide or more),
  unless a sound placed within 8 m stands for it or the export says `"fall_sounds": false`. The shared hak gains the falls'
  shaders, materials and textures, and is built again whenever a switch changes what it holds. Design:
  [Falling water](../docs/DESIGN-falling-water.md).
