SPDX-FileCopyrightText: 2026 plenarius
SPDX-License-Identifier: GPL-3.0-or-later

Showcase flights: the camera paths that film each showcase clip with nwn-director
(https://github.com/plenarius/nwn-director), so a refilm is exact. MOD is the area exported alone into a
module (landscaper export), with its hak and tlk folders beside it. The clips are filmed on the GPU at
1920x1080 and 30 frames a second (a GTX 1050), with an nwn-director whose flight pacing keeps a slow
carrier on time (its pull requests 50 and 51). looks.json is the Landscaper's looks, with snow-dusk added.

lake-valley-over-the-bridge.json (clips/lake-valley-over-the-bridge.mp4):
  nwn-director film MOD --local --time dusk --flight lake-valley-over-the-bridge.json --hak-dir hak --tlk-dir tlk

canyon-behind-the-fall.json (clips/canyon-behind-the-fall.mp4):
  nwn-director film MOD --local --looks looks.json --look golden-hour --flight canyon-behind-the-fall.json --hak-dir hak --tlk-dir tlk

dunes-low-pass.json (clips/dunes-low-pass.mp4):
  nwn-director film MOD --local --time dusk --flight dunes-low-pass.json --hak-dir hak --tlk-dir tlk

snowy-pass-up-the-saddle.json (clips/snowy-pass-up-the-saddle.mp4):
  nwn-director film MOD --local --looks looks.json --look snow-dusk --flight snowy-pass-up-the-saddle.json --hak-dir hak --tlk-dir tlk

cave-down-the-halls.json (clips/cave-down-the-halls.mp4):
  nwn-director film MOD --local --flight cave-down-the-halls.json --hak-dir hak --tlk-dir tlk

forest-over-the-bridge.json (clips/forest-over-the-bridge.mp4), with the client's anti-aliasing at 2 instead of 4, which
keeps the forest near 30 frames a second on a GTX 1050:
  nwn-director film MOD --local --flight forest-over-the-bridge.json --hak-dir hak --tlk-dir tlk

swamp-channel.json (clips/swamp-channel.mp4):
  nwn-director film MOD --local --time dusk --flight swamp-channel.json --hak-dir hak --tlk-dir tlk

plains-along-the-wall.json (clips/plains-along-the-wall.mp4):
  nwn-director film MOD --local --flight plains-along-the-wall.json --hak-dir hak --tlk-dir tlk

Each clip is then trimmed of its first second or two and of the camera's last settle (canyon-behind-the-fall of its
first 8.6, where a boulder stands before the camera, and forest-over-the-bridge to 50.5 seconds), and encoded with x264
(crf 22, at most 6 Mbit/s) for the page. A still is a frame of its clip.
