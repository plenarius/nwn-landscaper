- **Check paths: routes through many placeables.** The game's route search tests every placeable on each line it tries, so
  among hundreds of trees it runs out of time on searches the route check thought it finished, and the player walks a
  straight line into the trees instead. The check now does the same tests and counts their time: in a forest of 615 trees
  its verdicts went from 514 to 531 of 535 clicks matching the game's. Areas with few placeables check as before.
