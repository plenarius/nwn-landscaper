- **Placeables, doors and creatures take the row the game counts.** The game skips a blank line between a placeables, door or
  creature appearance table's rows; the editor counted it as a row, so with such a table in a hak every row after it was one
  off: an imported area's placeables drew another row's model, and the Place panel wrote rows the game read as the next one.
  `LS_BLANK_ROWS=1` keeps the old count, to compare. From ajh-finux's fork.
