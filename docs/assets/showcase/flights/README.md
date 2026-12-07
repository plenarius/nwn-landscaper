# Showcase flights

The camera paths that film each showcase clip with [nwn-director](https://github.com/plenarius/nwn-director), so a refilm
is exact. `MOD` is the area exported alone into a module (`landscaper export`), with its `hak` and `tlk` folders beside it.

| Flight | Films | Command |
|---|---|---|
| `lake-valley-dusk-to-night.json` | `clips/lake-valley-dusk-to-night.mp4` | `nwn-director film MOD --local --cpu --slow 0.25 --flight lake-valley-dusk-to-night.json --hak-dir hak` |
| `lake-valley-camp-night.json` | `lake-valley-camp-night.webp` (still) | `nwn-director film MOD --local --stills 2 --time night --fov 24 --flight lake-valley-camp-night.json --hak-dir hak --tlk-dir tlk` |
| `canyon-floor-to-rim-golden.json` | `clips/canyon-floor-to-rim-golden.mp4` | `nwn-director film MOD --local --cpu --slow 0.25 --time dusk --flight canyon-floor-to-rim-golden.json --hak-dir hak` |
| `dunes-low-pass.json` | `clips/dunes-low-pass.mp4` | `nwn-director film MOD --local --cpu --slow 0.2 --time dusk --flight dunes-low-pass.json --hak-dir hak --tlk-dir tlk` |
| `snowy-pass-up-the-saddle.json` | `clips/snowy-pass-up-the-saddle.mp4` | `nwn-director film MOD --local --cpu --slow 0.25 --time dusk --flight snowy-pass-up-the-saddle.json --hak-dir hak` |
| `forest-up-the-stream.json` | `clips/forest-up-the-stream.mp4` | `nwn-director film MOD --local --cpu --slow 0.25 --flight forest-up-the-stream.json --hak-dir hak` |
| `swamp-channel.json` | `clips/swamp-channel.mp4` | `nwn-director film MOD --local --cpu --slow 0.25 --time dusk --flight swamp-channel.json --hak-dir hak` |

Not here yet: the flights of `clips/plains-over-the-crest.mp4` and `clips/cave-down-the-halls.mp4`.
