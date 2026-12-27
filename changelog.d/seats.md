- **Seats:** the engine tells the editor which placeables are seats and where a sitter faces, by the game's own rule
  (`/api/seat`): a placeable whose `OnUsed` script calls `ActionSit`, or, with no script or one it can't read, a model
  `placeables.2da` names for a chair, bench, stool, throne or the like. `/api/blueprint-model` gives a placeable's `OnUsed` script
  (`used`) ([Things](../docs/handbook/things.md#seats)).
