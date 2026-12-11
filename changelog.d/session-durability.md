- **Shared editing: a save needs two editors' word, and the log survives a power cut.** With two or more editors in a live
  session, the engine asks for a snapshot only once two report the same area, and works the fingerprint out from the snapshot
  itself before saving it: an editor whose area differs, by a bug or on purpose, can't save it over the others'. Editors that
  all differ load the area again once; if they still differ, one is enough until the next save, as before. Each command is
  flushed to the disk before it is acknowledged, so a power cut loses none that was taken.
  [Saving](../docs/DESIGN-shared-editing.md#saving).
