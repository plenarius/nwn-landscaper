# Getting started

Install the Landscaper, make your first area and find your way around the view.

To see it done first, watch the [videos](videos.md): one small area built up a tool at a time.

## Install the Landscaper

From 0.7.0 the Landscaper is an app: install it, start it, and the editor opens in a window of its own with the engine inside
it. Take the download for your system from the [releases](https://github.com/plenarius/nwn-landscaper/releases):

| System | Download | Page |
| --- | --- | --- |
| Windows 10 and 11 | `nwn-landscaper-X.Y.Z-windows-x86_64-setup.exe` | [Windows](install-windows.md) |
| macOS 11 and newer | `nwn-landscaper-X.Y.Z-macos-universal.dmg` | [macOS](install-macos.md) |
| Linux | `nwn-landscaper-X.Y.Z-linux-x86_64.AppImage`, or `nwn-landscaper_X.Y.Z_amd64.deb` | [Linux](install-linux.md) |

On Windows, `winget install Plenarius.NWNLandscaper` installs it too, and on macOS
`brew install --cask plenarius/tap/nwn-landscaper`.

You need the game itself, Neverwinter Nights: Enhanced Edition. The Landscaper reads its files and ships none of them. The first
start looks for the game, asks for its folder when it can't find it, and builds the texture library from it:
[The first start](first-start.md).

Two other ways in:

- **[The program alone](program-alone.md):** the zip or tar archives, for the command line, a server, or your own browser.
- **[Try it in your browser](try.md):** the editor and its engine in a web page, nothing to install.

!!! note "No engine, sculpting only"
    When the page says *No engine: sculpting only*, the engine isn't answering. You can still shape the ground, and the editor
    keeps your area until the engine is back, but textures, import, export and the game's models need the engine. In the app,
    close it and start it again; with the program alone, start the program again.

## Make an area

**File > New area** (`N`) asks for:

- **Name:** 1 to 9 letters, digits or `_`. It starts every resref the area exports.
- **Module:** the game module it goes into. Leave it empty for a module of its own, or name another area's module to link the two
  (a cave beside its surface).
- **Size:** 3 to 32 tiles each way; a tile is 10 m.
- **Start from:** a card each, with a picture of what it makes; hover over one, or pick it, for a line on it. The arrow keys move
  between them. **Blank** is flat ground, gentle or rough hills, a cave or an interior (solid rock to cut passages or rooms
  out of). **Starter landscapes** are a canyon, a snowy mountain pass, a dune desert, a valley with a lake and a descending
  cave; they come painted, lit and with their weather, and come out different each time.
- **Start height** (flat ground and hills only): start high (a plateau) to dig valleys down into it.
- **Roof height** (a cave or an interior only): how high the roof is over the floor ([Roof height](caves.md#roof-height)).

![The New area dialog](../assets/handbook/new-area.webp)

**File > Open a showcase** opens a copy of one of the [showcase](../showcase.md)'s finished areas: the forest, swamp, plains,
lake valley, canyon, mountain pass, dunes or cave descent, to look round and change. The copy is a new area of yours, under the
showcase's name (`lsforest`) or, when you have an area of that name, the next free one (`lsforest2`); it never replaces an area.
Each card says what its area costs to export: its size in tiles and metres, its hak's size and its baked objects.

**File > Open** (`O`) opens another of your areas, or imports one: from your module's source, or from a `.mod` or `.erf` you
upload. An imported area keeps its tileset's own textures, and its placeables, creatures, doors and scripts come with it on
export. The tiles you leave as they were stay the original tileset's own tiles in the export: they look and walk exactly as
before and cost nothing in the area's hak. Only the tiles you change are built again ([what goes into the
game](export.md#an-imported-areas-tiles)). A file in your areas folder that can't be opened (a name longer than 9
characters, a `name` that isn't its file's name, or broken JSON) is listed greyed below your areas, with the reason. Each
area's row says where it came from, when that was recorded: imported from the module (and which area), from your own file, made
new, a copy of a showcase area, opened from an area file or cut from a canvas.

**Area > Swap tiles** (an imported area only) changes one tile for another of its tileset. Click a tile, then **Next** and
**Back** (`]` and `[`) step through the tiles that fit there: the same ground at each corner, at the same heights, and the same
road, stream or wall across each edge, so the tile still meets its neighbours. Each step brings the new tile's ground, trees and
rocks as an import makes them, and the export keeps it and its neighbours as the tileset's own tiles. Each step is one undo.
Tiles of a piece of several tiles (a big building, a 2 by 2 rock) can't be swapped. In a live session, the others see the new
tile's ground after they reload.

The engine saves each change a moment after you make it, and the File menu says so at its top. There is no Save button: Ctrl+S
(⌘S on a Mac) saves at once and says that too. On a team server, **File > Save version** keeps a named copy in the team's
history.

## Make room for the map

Click the chevron on the edge of the left sidebar to narrow it to a column of icons. Select and Draw stay at the top.
Click the chevron again to bring back the tool names. **Brush options** below the map stays available in either mode.

**Help > Appearance…** sets the size of the editor controls and the size of its text separately.
These choices stay in this browser and do not change your areas.

## Move around

| Do | Mouse | Keys |
| --- | --- | --- |
| Sculpt or paint | left-drag | |
| Turn the view | right-drag | Shift+arrows |
| Move the view | middle-drag | arrows |
| Zoom | wheel | `+` `-` |
| Look straight down | | `Home` |
| Frame the area | | `F` |
| Brush size | Alt+wheel | `[` `]` |
| Undo, redo | | Ctrl+Z, Ctrl+Y |
| [History](history.md): every edit, to take any back | | `Y` |

The view turns round, zooms toward and moves by the ground at its middle: point the middle of the view at what you want to
work on, and the wheel takes you there. After **Focus**, it turns round and zooms toward what it focused on until you move the
view.

Each tool has a key, shown under its button. The status bar shows the position, height and tile under the cursor, and whether
creatures can walk there. **Walkable** (`W`), in the top bar beside the path check, tints ground too steep to walk in red, by
the rule the export uses.

### Your own keys

**Help > Keyboard shortcuts…** (`F1`) lists every shortcut, and the fixed keys and mouse buttons under them. To give one other
keys, type them in its box (`Ctrl+Shift+Z`, `G`, `Left`, `F2`, a comma between two) and press **Save**; an empty box leaves it
without a key. A key that another shortcut uses in the same place is refused, with a line naming that shortcut: change that one
first. The keys of a selected object (move, turn, remove) may share a key with a tool, as they win while one is selected. F1,
F5, Ctrl+S, Enter, Escape and the browser's own keys (Ctrl+W, Ctrl+T, Ctrl+C...) can't be taken. **Defaults** puts every key
back. Your keys are kept in your browser, for you alone: on a team server each person has their own.
