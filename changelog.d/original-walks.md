- A rebuilt imported tile is walked on the original tile's walkmesh and path node wherever you left it as it was, and on your
  own ground only where you changed it, so creatures walk it as they did in the original area. The rebuilt walkmesh could close
  narrow gaps between rocks that the original lets a creature through, and a passage along a tile edge the original's path nodes
  served. Your change counts however small it is against the original's faces: a thin fence or a single rock across a wide face
  blocks all along, a raised cell walks at its new height, and a gate you leave in a fence stays open. A tile whose change would
  leave the original's path node wrong, such as a fence cutting one node's ground in two or a rock removed between two nodes'
  ground, or whose merge would cost the game's path search past its limit, is built as any other tile. Ground at the tile's edge
  that a change cuts off from every way out, such as a fence across a corner, is closed; ground no node reached in the original
  stays as it was. A painted path or a shore across one of its faces splits it, so each part takes its own sound
  ([Export](../docs/handbook/export.md#an-imported-areas-tiles)).
