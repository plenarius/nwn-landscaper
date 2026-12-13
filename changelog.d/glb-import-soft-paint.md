<!-- markdownlint-disable-file MD041 -->
- **An imported diorama paints as one surface, not splotches.** A model's light is baked into its colours, so one meadow came
  in as bright and olive groups with a hard line between them. Groups of one surface in different light now join under one
  texture, groups blend into each other over a few metres, and texture matching passes over patchy textures (snow through
  heather blotched a mountain). Grey boulders standing in the grass are taken off the ground and listed in
  `NAME.features.json` with their size, height and colour, for the editor to place as rocks. A river ending in a lake keeps
  clear of the lake's banks, and dry stretches under 2 m are dropped, so the editor draws every feature of the five models it
  was tried on. See [An area from a 3D model](../docs/handbook/model.md).
