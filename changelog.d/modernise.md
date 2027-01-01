- **AI:** the engine says which original texture lies under each sample of an import (`/api/import-ground`), for the AI's `modernise`.
- **Editor:** a season tree is drawn in its colours, in the season asked for (`/api/texture?season=`), and a surface the game's shader
  works out from the screen is no longer drawn as a solid block.
- **Export:** past the area's edge, a model's surface that its own shader works out from the screen is left out, no longer a solid block.
- **Export:** once an import's ground is all painted over, the pieces of it left under its rocks, fences and houses go too. They kept
  their tiles and the ones around them baked, softer than the blended ground beside them and past the area's edge.
