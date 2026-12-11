- **Path check: routes on the walkmesh the game gets.** The check simulated each tile's walkmesh as the plan made it, but the
  export simplifies it where the ground is plain, and the game searches the simplified one: its larger faces change where a
  search goes and how long it takes, and a click that starts on one of their edges can find no path at all. The check now
  walks the simplified walkmesh, so it no longer promises forest routes the game gives up on.
- **Path check: forest clicks priced as the game spends its time.** After the placeables, the game tests each line for creatures
  by scanning every object east of it, so among many placeables a search in the west of an area runs out of time much sooner
  than one in the east. The check now pays for that scan, measured in the game, and no longer plans forest clicks the game gives
  up on.
