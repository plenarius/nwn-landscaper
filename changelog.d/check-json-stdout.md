- `landscaper check --json` (and `canvas-export`) prints only its report on standard output, so a script can read it as JSON
  as it comes: the export's log lines (path nodes, tile levels, textures and the like) go to standard error.
