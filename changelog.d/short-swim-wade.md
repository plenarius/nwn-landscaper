- **Tall creatures wade deeper in the short swimmers' band.** At swim depth with a short swimmers' row, the walkmesh follows
  the bed down to the band's deeper end instead of stopping at 0.9 m, then rises back to swim depth as a slope. A team server
  may set the band's depths (`LANDSCAPER_SHORT_SWIM_DEPTHS`), and the export writes the water's height into the area
  (`ls_water_z`) where all its water is one level, so a swim script can lift a short swimmer standing deeper.
