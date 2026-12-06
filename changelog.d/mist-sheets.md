- **Mist sheets.** The Ambience tool's water mist and ground fog are drawn as faint stacked sheets with a shader of their own
  instead of flat particles: drifting wisps over the painted spots, following the ground or the water, soft where they meet the
  ground, rocks and bodies, with no seams between tiles and none hanging past a cliff's edge, thicker at eye level and seen
  from high above, and dark at night. Areas keep their placements and look different on their next export. The pack sets each
  kind's reach, heights, and colour and density by day and at night (`sheets` in `pack.json`); `SetTileAnimationLoops` still
  clears them for a tile.
