<!-- markdownlint-disable-file MD041 -->
- **Stones, cobbles and floors with relief in the game.** A library texture can have a normal map (`<id>_n.png`, the
  catalog's `normal`), from a texture pack (`files.normal`), a list's `normal` (`normal_green: "down"` for DirectX's) or a
  `<name>_n` picture beside one for `textures build`. It goes into `ls_textures.hak` as a DXT5nm `ln_<id>`, and the ground's
  shaders light it: tiles of one texture, and blended ground where textures meet (all of up to four paints a tile, the two
  covering most of five or six, one of seven), at the game's per-pixel lighting, without darkening the ground. Baked mixed
  tiles stay flat. See [Relief: normal maps](../docs/handbook/paint.md#relief-normal-maps) and
  [Texture packs](../docs/TEXTURE-PACKS.md).
