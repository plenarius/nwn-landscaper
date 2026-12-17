- **Large exports waiting their turn count against the large bodies.** An export job or a look in game with an area over
  8 MB keeps one of the three large-body turns while it waits for the export's turn, and gives it back once it runs, so
  queued jobs can't hold more large areas in memory at once.
