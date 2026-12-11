- **Path check: routes on the walkmesh the game gets.** The check simulated each tile's walkmesh as the plan made it, but the
  export simplifies it where the ground is plain, and the game searches the simplified one: its larger faces change where a
  search goes and how long it takes, and a click that starts on one of their edges can find no path at all. The check now
  walks the simplified walkmesh, so it no longer promises forest routes the game gives up on.
