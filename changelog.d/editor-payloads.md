<!-- markdownlint-disable-file MD041 -->
- **The editor downloads far less for models, bridges and large textures.** `GET /api/texture/<name>` sends a texture larger
  than 1024 pixels a side scaled down to 1024 (shape and see-through parts kept), and keeps it for the next ask: a 2048 texture
  was a 10 MB PNG, now 2.4 MB, and 0.02 s when asked again rather than 0.2 s. The game, previews and exports keep every texture
  whole. `GET /api/model` and `GET /api/bridge` write positions to the millimetre and UVs to 1/10,000 rather than 17 digits,
  and every JSON answer of 8 KB or more is gzipped when the browser accepts it: a 40 m bridge of a kit was 80 MB in 4.3 s, now
  7.8 MB in 0.55 s; a large placeable 1.7 MB, now 0.15 MB ([team server](../docs/TEAM-SERVER.md#requests-from-other-sites)).
