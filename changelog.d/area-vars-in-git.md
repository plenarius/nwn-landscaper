- An area's local variables (those set in Area settings, and the water height `ls_water_z`) now go where the game reads them,
  the area's GIT. They went into its ARE, where a script found nothing. An area exported before moves its variables over on
  its next export.
