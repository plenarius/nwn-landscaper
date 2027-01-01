# An AI in the session

An AI can join an area you [share live](share-live.md) and work on it with you: it sees the map, changes it with the same
edits you make, and talks with you in the session's chat. It joins through MCP (the Model Context Protocol), from an AI
client you already use, such as Claude Code or Claude Desktop. The Landscaper runs no AI of its own: the client brings the
model, and the Landscaper's MCP server is the client's way into the session.

![The editor sharing an area with an AI: the hill and trees it made, Live: Ann (you), Claude (AI), and the chat](../assets/handbook/mcp.webp)

## What you see

- **In the people list** the AI is marked: `Live: Ann (you), Claude (AI)`.
- **Its changes** come in as anyone's do, a stroke or a placed object at a time. Your undo takes back only your own changes,
  and the AI's undo only its own. [History](history.md) lists the AI's changes too, and can take back any of them.
- **The chat** opens at the lower right while the area is shared. Type and press Enter to send; the AI's messages say `(AI)`.
  The × closes it, and **Chat** in the status bar opens it again with how many messages came meanwhile. Everyone in the
  session sees the chat, people and AIs alike. It is plain text, 2,000 characters a message, and the session keeps the last
  200 messages while it is open; it is never part of the area, its saves or its undo.

## Set it up

The MCP server comes with the Landscaper's download (the archive, not the installers): `web/mcp/server.js` in the folder you
unpacked, its packages beside it. It needs [Node.js](https://nodejs.org/) 24 or later.

1. Find `web/mcp/server.js` in the unpacked download. With an installer, or to work on it, get the editor's files at the
   version of your Landscaper (the same release tag) and install the server's two packages instead:

    ```sh
    git clone --branch vX.Y.Z https://github.com/plenarius/nwn-landscaper-web
    cd nwn-landscaper-web/mcp
    npm ci
    ```

2. Start the Landscaper (the app, or `landscaper serve`), open the area and click **Share live**. The area must be saved once.
   To start from nothing, ask the AI for a new area instead, then open it and click **Share live**.
3. Add the server to your AI client, as below. Its options, or the same in the environment:

   | Option | Environment | What it is |
   |---|---|---|
   | `--engine URL` | `LANDSCAPER_URL` | The engine; `http://127.0.0.1:8765`, the app's and `landscaper serve`'s, when not given |
   | `--name NAME` | `LANDSCAPER_NAME` | How the others see the AI; `AI` when not given |
   | `--area NAME` | `LANDSCAPER_AREA` | An area to join at once; else the AI joins one with its `join_area` tool |

### Claude Code

```sh
claude mcp add landscaper -- node /path/to/nwn-landscaper/web/mcp/server.js --name Claude --area town
```

Then ask in Claude Code, for example: "Raise a small hill near the middle of the area and tell me in chat." Claude Code asks
before each tool the first time; `/mcp` lists the server and its tools.

### Claude Desktop

Add the server to Claude Desktop's configuration file (Settings, Developer, Edit Config:
`claude_desktop_config.json`), then restart Claude Desktop:

```json
{
    "mcpServers": {
        "landscaper": {
            "command": "node",
            "args": ["/path/to/nwn-landscaper/web/mcp/server.js", "--name", "Claude", "--area", "town"]
        }
    }
}
```

On Windows, write the path with forward slashes or doubled backslashes (`C:/Users/you/nwn-landscaper/web/mcp/server.js`).

### On a team server

An AI can't sign in through the team server's sign-in page, so for now it joins only on your own machine (the engine at
`127.0.0.1`). Tokens for AIs on a team server are planned: see [the design](../DESIGN-shared-editing.md#ai-participants).

## What the AI can do

Places are in metres: `x` east and `y` north from the area's south-west corner, as the editor's grid shows them. Every edit
answers whether it changed anything, its place in the session's order, any error, and a short summary (the heights in the
part it changed, the objects added).

| Tools | What they do |
|---|---|
| `join_area`, `session_info` | Join an area's live session; the area's size, kind and textures, who is in, the last chat; an import's own objects by kind and its transitions, with where they lead; an import's baked pieces by kind |
| `new_area` | Makes a new area from any of New area's starts, with its size, start height, roof height (a cave or an interior) and module, and joins it; an area with that name is replaced only when asked, and with people in it only once one of them says yes in the chat |
| `view_map` | The map from above, drawn in a fraction of a second: textures, slopes, water, walls, fences, hedges, bridges, objects and things (an import's own too, transitions in yellow), a grid in metres |
| `inspect_region` | A rectangle, or one point, in numbers: heights, textures by share, water, objects, things and an import's own objects in it; each baked piece with its kind (tile, tree, plant, rock, structure), size and textures |
| `list_textures`, `list_placeables`, `list_blueprints`, `list_starters` | What there is to paint (each texture with its colour, to keep one surface in textures of nearly one colour), place (with its size in metres) and add, and what `new_area` can start as |
| `stroke` | A brush stroke: raise, lower, smooth, flatten, paint, dig, chasm (radius 0.5 to 50 m, at most 2,000 points); paint takes `turn` and `mirror`, fades at its edge by default (`softness` 0.6) and grows `cover` on the ground (pebbles, grass, weeds, flowers or mixed, by `cover_amount`; `cover_only` keeps the texture); a stroke that would move an import's cliffs is refused, naming the tiles, unless `over_cliffs` is set |
| `fill_shape`, `draw_road`, `remove_road` | Paint an outline's inside, fading over 3 m at its edge by default (with `turn` and `mirror`, as every tool that takes a `texture`, and `cover` as `stroke`); a road along a curve (soft-edged, levelled, fording the streams it crosses, wider or narrower in sections), redrawn or removed by its id |
| `draw_stream`, `remove_stream` | A stream's bed cut along a curve, dry or holding water, with pools or narrows in sections; out of a lake it starts at the lake's level and steps down past the ground that holds it; cut anew or removed by its id |
| `draw_lake`, `draw_coast` | A lake's bed inside an outline by a depth profile, or a sea bed beside a shore line, dry or holding water; `remove_stream` removes them |
| `draw_cliff`, `remove_cliff` | One side of a curve raised (or both, or a plateau inside an outline); redrawn or removed by its id, its height with it, also from ground shaped since |
| `draw_forest_edge`, `remove_forest_edge` | Placeables planted beside a curve or inside an outline, by spacing, density and seed |
| `draw_waterfall`, `remove_waterfall` | A waterfall poured over a line on the lip of a drop, to the ground or a height, with or without its sound |
| `draw_megalith` | A stone circle: a placeable blueprint placed evenly round a centre and a rim, as one group that one `undo` takes back |
| `draw_bridge`, `remove_bridge`, `find_game_textures` | A bridge from bank to bank (planks, stone arch on one arch or several on piers, rope or a server's kit), straight or bending through points, changed or removed by its id; its parts in textures of the game's or a hak's, which `find_game_textures` finds by name with each one's colour (for `draw_wall` too) |
| `draw_wall`, `remove_wall` | A dry-stone field wall (coursed or rough), a fence (post and rail, picket, wattle, zigzag rail, buck and rail, wrought iron with or without a low wall under it, palisade with its stockade gate) or a hedge, clipped or of dead branches, along a line or closed in a ring, new or worn, bare or mossy, clean or with soil and weeds at its foot, with ivy on it or not, of the stone, wood, iron or leaves you choose and as dark, with corners, gates and gaps in it, joined to the walls it ends on, changed or removed by its id |
| `draw_entrance`, `remove_entrance` | Any of the Entrance tool's kinds cut into a slope, a cave's wall or flat ground, changed or moved by its id, and linked to another area's door; where one can't go, it says where near by it can. Removing one puts the ground back. `view_map` marks them in yellow |
| `room`, `ramp`, `water_add`, `water_level`, `water_drain` | Rooms in a cave, ramps, and water |
| `draw_descent` | A cave's way down of several floors: halls side by side, each lower than the last, joined by walkable ramps; it says where each hall is and how deep |
| `edit_by_rule` | Paint, raise, lower, scatter or replace one texture with another wherever the ground meets conditions (slope, height, distance from water, cliffs, objects or a texture), broken into patches by noise (below) |
| `modernise_brief`, `modernise` | Give an imported area new trees and ground in one go, its layout kept (below) |
| `rebuild_brief`, `clear_for_rebuild`, `move_originals`, `remove_originals`, `refill_band`, `check_paths` | Rebuild an imported area on a clean slate in its spirit, its transitions kept and joined (below) |
| `fill_ambience`, `place_ambience`, `clear_ambience` | Particles where the area calls for them (mist, fireflies, light shafts), or one kind at points; birds. Its pictures sketch them as dots |
| `place_objects`, `scatter`, `remove_objects` | Objects one by one, or scattered along a stroke from a seed; `scatter` with `creatures` strews placed creatures instead (at most 20 a call) |
| `age_objects` | Wears baked objects, grows moss and ivy on them, or ruins, abandons or burns them (`place_objects` takes the same as `age`) |
| `level_objects` | Levels the ground under placed objects, as Place's **Level the ground under it**, so a building's door meets the ground; `level_pct` from 0 to 100, or null to turn it off (`place_objects` takes `level_pct` too) |
| `paint_lights` | The tiles' own lights, as the Light tool gives them: a look or two colours, on some tiles or all |
| `add_things`, `edit_thing`, `remove_things` | Creatures, waypoints, triggers, doors and the rest |
| `list_looks`, `set_look` | The area's look by name: light, sky, fog, water, moving grass, weather, music and ambient sound, all in one undo step |
| `set_roof` | A cave's or an interior's roof height, and the ceiling height it keeps over every floor |
| `set_area` | Any other of the area's settings, by its path |
| `undo`, `redo` | Its own last change, as yours |
| `chat_send`, `wait_for_chat` | Talk; wait until a person says something |
| `look_around` | Pictures from cameras it places, as the editor's 3D view draws the area: a person's eye on a path, or higher (below) |
| `references` | The pictures the people gave the area (Area > Underlay): looks to match with what to take from each, and maps laid on the ground with where they lie |
| `add_reference` | Keeps a picture file on the MCP's machine with the area, as a look to match (with a note) or a map laid over it, so everyone in the session has it |
| `review_area` | The area reviewed as a player would find it before the work is called done: eye-level pictures at each transition and entrance, past each edge (in a cave, of its halls), of its walls and along the roads, and checks for streaks past the edge, floating or sunk objects, bare steep faces, empty ground and the paths; and what the game will make of it that no picture shows: its sky as the module's `skyboxes.2da` gives it, where each door and transition leads (on a server with the review service), and models the engine can't load; the area's looks to match come after its pictures, to judge them against |
| `look_in_game` | The area as the game draws it (below) |
| `export_area` | Builds the area into its module, once a person in the chat has asked for it or said yes: it reads the chat itself, and asks there when nobody has. A yes covers the areas it was asked for or names, for half an hour. It never publishes |

## Modernise an imported area

An old area keeps its layout, paths, buildings and transitions, and gets new trees and ground. The AI chooses the trees and
textures; the tool puts them where the old ones were.

- **`modernise_brief`** reads the area and changes nothing: its trees by kind and height, its forest walls, the trees it has as
  placeables, and its ground textures by share and colour.
- **`modernise`** takes each old tree out, found by its trunk, and plants one of the chosen models on the same spot, of its kind
  and near its height. It paints one meadow over the ground picture, with the paths, fields and paving the AI names where they
  were, and grows and plants the scenery past the edge. The tiles' rocks and cliff feet stay as they are.
- **Ways through are checked** before and after. A narrow strip only the old tiles let a player along is widened, and anything
  that can't be reached any more is told.
- **Trees players harvest stay:** a tree placeable with a script, or that can be used, is told as in use.

## Rebuild an imported area

Reworking an import keeps its tiles and improves them. Rebuilding starts again: the AI keeps what the area connects to and
what it is like, and makes new landscape. You choose which when you start the AI on an area.

- **`rebuild_brief`** reads the area: its transitions to other areas, each on its edge; its other doors, waypoints,
  creatures, placeables, sounds and triggers; the structures its tiles had; its tileset, ground textures by share, what its
  pieces were made of, and its light and fog; and a map a tile to a cell of its water, cliffs, land and heights.
- **`clear_for_rebuild`** paints the old tile ground over with one texture, takes out the tiles' baked pieces (but those it
  is told to keep), rounds off the tiles' terraces while keeping the big shape, and sets every original back on the new
  ground. The pieces it keeps, a dock or a ship, keep their height from then on, whatever is done to the ground under them,
  and the rounding leaves their ground alone. The import's water, a body a tile, is joined into whole seas, and the band
  past the edge is filled again from the new ground, so the scenery beyond the edge goes on with the new land and sea. It
  says how many undo steps take it back. The export then builds every tile as the Landscaper's own, and keeps
  the area's tag, scripts, sky and original doors and transitions.
- **`move_originals`** and **`remove_originals`** move or take out the area's own things where the new landscape wants
  them. A transition can't be taken out, and moves only along its edge, where it meets the next area.
- **`refill_band`** fills the band past the edge again from the area's edge as it is when the rebuild is done.
- **`check_paths`** runs the export's path check on the AI's copy: a player's clicks across the area, and whether every
  transition and door can be walked to from the others (a door from ground within 4 m of it), the Landscaper's own
  waypoints, transitions and entrances among them. It names those cut off from most of the rest. Waypoints the transitions
  don't reach are listed apart, as a bird's perch may be meant so. It also names each wall's gate that can't be used, the
  passages the game's tiles shut, and the walkable ground nobody can get to, such as a yard with no gate.

## Look around

`look_around` is how the AI sees what it changed the way someone there would: it stands a camera at a point, at a height above
the ground (1.7 m is a person's eye), looks at another point, and gets the editor's 3D view of its own copy of the area from
there, in the area's light, with its objects, walls, creatures, doors and placeables. It draws in a hidden Chrome or Chromium
on the machine the AI's server runs on, with its GPU when it can reach one: the first picture loads the area's models (a few
seconds), each one after takes a fraction of a second. Without a GPU it draws in software, a few seconds a picture.

- **It needs Chrome or Chromium:** an installed Google Chrome, or `LANDSCAPER_BROWSER` set to a Chrome or Chromium program.
  Without one it says so; the other tools work as before.
- **It only reads:** the hidden page asks the engine for textures, models and the import's objects, and saves nothing.
- **What it can't draw it names:** creatures need a team server, which has their looks.
- **Seasons:** `seasons` shows each picture in spring, summer, autumn or winter: season trees in their materials' colours, the grass
  turned, snow on what faces up. It is a sketch: in the game the trees' own shaders draw the seasons. `review_area` has it too.
- **Torches burn in it:** the flames and smoke of doors, placeables and objects not baked into the ground are drawn, held at one
  moment, so the same area gives the same picture. The light they throw on the ground isn't drawn, nor is the weather.
- **It is the editor's drawing,** not the game's: for that, `look_in_game`.

## Edit by rule

A brush goes where the hand takes it; nature puts things where the ground calls for them. `edit_by_rule` works that way: each
condition is a range of something the ground has, and the edit happens only where every one holds.

- **Conditions:** `slope` in degrees, `height` in metres, and distance in metres from `water` (0.1 m deep or more), from a
  `cliff` (ground steeper than 45°), from `objects` (or only some models), from a `texture`, or on an import from its
  `original` ground of some surfaces (its old dirt roads, its beaches). Each has `min`, `max` and `soft`, how far inside
  its ends the edit fades in, so its edges blend.
- **Noise** breaks it into patches: `scale` metres across, keeping `cover` of the ground. `region` keeps it inside a rectangle.
- **Actions:** `paint` a texture, `raise` or `lower` by up to `amount` metres, or `scatter` placeables at a `density` per
  100 m². On an import, a rule keeps off what its tiles built (ground walked as wood, metal, carpet or paving stone: docks,
  decks, squares; the stone at its cliffs' feet is rock and isn't kept off) unless `over_built` is set; paint keeps off its
  cliff faces, whose texture would stretch, and raise and lower keep 3 m from its cliffs, unless `over_cliffs` is set.
- **A scatter says what it did:** how many it placed and where, and how many places it skipped as too near a thing or too
  steep. An import tile's fixed part counts as no thing here, nor for `objects`: it stands at the tile's middle but spans
  the tile.
- **It says how much ground it took,** fully and partly, and what it kept off, and changes nothing when no ground meets the
  rule.
  Every editor works out the same result from the same area and rule, so the edit is one command, and one `undo` takes it back.

For example, flowers in the grass near a shore: paint where `water` is 1 to 25 m (soft 6), `slope` at most 15° and, on an
import, the `original` ground was grass (at most 0 m from it), with noise 10 m across covering half.

## Look in game

`view_map` is the AI's quick look, drawn from its own copy of the area. `look_in_game` is the game's own drawing: the engine
exports the AI's copy into a temporary folder (never your `hak` or `modules` folders) and [nwn-bake](https://github.com/plenarius/nwn-bake)
draws it straight down, or from a corner at 30°, with the game's models and textures.

![An area drawn by look_in_game from the south-west: a hill with its top painted, and three trees](../assets/handbook/mcp-look.webp)

- **It needs the game's files** where the engine runs; without them it says so.
- **It draws no flames or smoke,** so a lit torch looks unlit: `look_around` shows them.
- **It is slow:** the export comes first. A 4 by 4 tile area took 9 to 48 seconds on a 6-core machine, the longer when the
  engine built its texture hak for it; another view of the same area took 2 to 4 seconds, and the same view again came at once
  from the engine's cache. A large area takes minutes. The AI is told roughly how long, and asks again for the picture.
- **Blended ground is drawn blended,** as the game draws it. Ground the export bakes into a tile's picture is baked at 256 pixels
  a tile for the look.
- It takes its turn with exports and checks: one heavy job runs at a time.
