<!-- markdownlint-disable-file MD041 -->
- **Bridges have a model, made to their span.** A bridge is built of wood planks on beams, with posts down to the ground under
  it and rails, or as a stone arch with its feet in the banks and parapets, in the game's own textures. It is baked into the
  tiles it crosses and casts shadows, its posts block walking under it, and its deck ramps from each bank to its height. An
  area file's bridge takes `style` (`planks` or `arch`) and `rails`. `GET /api/bridge` gives the editor the same model.
  **Check paths** walks every bridge from bank to bank on its deck, and warns of one it can't cross. See
  [Bridges](../docs/handbook/draw.md#bridges).
- **Bridge kits.** A server's `bridge_kits.json` (in the data folder, or the file `LANDSCAPER_BRIDGE_KITS` names) lists kits of
  three placeable models, a start, a middle and an end, each with its deck height and walkable width. A bridge of style
  `kit:<id>` lays the start and end at its banks and the middle between as often as it fits, stretched to fit exactly, baked
  and walked like any bridge. `GET /api/bridge-kits` lists them. None ship. See [Bridge kits](../docs/handbook/draw.md#bridge-kits).
