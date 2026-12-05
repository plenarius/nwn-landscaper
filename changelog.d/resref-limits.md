- **An area imported before 0.8.3 exports without importing it again.** Such an import kept texture names past 16 characters
  (its cliffs, its objects and the textures it copied), and the export stopped on them with "resref ... is longer than 16
  bytes". The export now reads them by their first 16 characters, as the game does.
- **A tile drawing more than 36 materials exports.** Its 37th material's name was 17 characters; materials past 36 now take the
  next letter (`n0` after `mz`), so every name stays within 16.
- **A particle pack naming a texture past 16 characters is refused when it is read**, with the name, instead of stopping the
  export of an area that uses it.
