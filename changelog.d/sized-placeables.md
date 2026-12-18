- A tree or rock you sized in Place shows at its size in the game. A baked object over 4 m tall is written as a placeable
  ([Trees as placeables](../docs/handbook/export.md#trees-as-placeables)), and one whose texture has a material of its own was
  written static. The game draws a static placeable at its model's size, so it showed at its normal size under a shadow of the
  size you gave it. A sized one is no longer static, and a re-export takes **Static** off a sized placeable that the toolset made
  static ([Place](../docs/handbook/scatter.md#place)).
