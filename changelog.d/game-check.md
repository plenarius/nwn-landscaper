<!-- markdownlint-disable-file MD041 -->
- **The engine says what the game will make of an area before it is exported** (`/api/game-check`). Its sky is read
  from the module's own `skyboxes.2da` as its haks give it: a row with no model for the area's time of day is no sky in
  game, only the fog's colour, and a model the game doesn't have is the same; a Landscaper sky hidden by another hak's
  table is said too. Its doors and transitions must lead to a door or waypoint the module or the area has, as the check
  before publishing says of an export. Nothing is written.
