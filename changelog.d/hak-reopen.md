<!-- markdownlint-disable-file MD041 -->
- **Haks replaced on disk are read without a restart.** The engine looks at the files of the haks and talk table it opened the
  game with every 30 seconds, and opens the game again when one was replaced, so a server whose haks are updated in place sees
  their new models, tables and textures. A hak that won't open yet leaves the game as it was until the next look
  ([configuration](../docs/CONFIGURATION.md#the-editors-haks)).
