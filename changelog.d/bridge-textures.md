<!-- markdownlint-disable-file MD041 -->
- **A bridge's parts take the textures you pick.** A style you like in a colour you don't, such as the dark rope bridge, can
  have its deck, wood, stone or rope in any of the game's or the haks' textures: the area file keeps them as the bridge's
  `textures`, and the 3D view and the export build it so. The editor picks them from thumbnails, which the engine now sends
  small (`/api/texture/<name>?size=64`); `/api/game-textures` finds them by name. See
  [Bridges](../docs/handbook/draw.md#bridges).
