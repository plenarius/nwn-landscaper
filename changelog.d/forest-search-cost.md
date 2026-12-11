- **Check paths: routes through many placeables.** The game's route search tests every placeable on each line it tries, so
  among hundreds of trees it runs out of time on searches the route check thought it finished, and the player walks a
  straight line into the trees instead. The check now does the same tests and counts their time. In a forest of 615 trees,
  every one-click verdict now matches the game. A route too long for one click is offered shorter clicks (down to 5 m) where
  trees make longer ones too slow, each planned from 1.5 m short of the last click, where a player clicking on stands. Areas
  with few placeables check as before.
