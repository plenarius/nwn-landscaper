<!-- markdownlint-disable-file MD041 -->
- **An imported area's sky is drawn from its own haks.** A sky named by a row of `skyboxes.2da` that only the import's haks
  have was looked up in the editor's game and drawn as no sky; the sky picture now asks for the area, and the engine reads
  that row and its model from the haks the import was made with.
- **What an imported area's ground was:** `/api/import-ground` says what each ground sample of an import walked as in its
  original tiles (dirt, grass, wood, stone and the rest), so the AI's rules can keep off a dock's planks or follow an old road
  though the editor draws the whole ground as one picture.
- **An import's original look, for a rebuild:** `/api/import-ground` also gives the import's tileset and its ground
  textures by share.
