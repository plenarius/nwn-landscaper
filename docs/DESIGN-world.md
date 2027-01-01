# Design: the world file and the World page

Status: steps 1 to 5 are built and in the **File** menu since 0.33.0 ([the handbook](handbook/world.md)). Step 6, team servers, isn't.

A builder opens one map of the whole module, sees which areas exist, how they join and where they lie, and clicks one to open it in
the Landscaper. This is the first step from the Landscaper to an NWN World Builder.

Words used here:

- **World file:** a small JSON file that says where a module's areas are.
- **World graph:** every area of the module and every way between them, read from the module each time.
- **Place:** a group of areas laid out together in metres, such as a town and its fields. It has one spot on the world map.
- **Pin:** that spot: a latitude and longitude, or kilometres on a flat map.
- **Way:** a one-directional link from an area to another: a door, a transition trigger, or one the module's scripts make.
- **Inside area:** an area reached through a door from the area it belongs to, such as a house, listed under that area.

## The short version

- **The module says what exists; the world file says where it is.** Names, sizes and exits are never copied into the world file,
  so the two can't disagree.
- **nwn-bake reads the module.** It already finds the ways between areas and draws every area, so the Landscaper doesn't do it a
  second time.
- **Two scales.** A place is pinned on the world map; its areas are laid out in metres around the pin. A planet and a village of
  160 m can't share one scale.
- **The module is never written.** Arranging saves the world file. Changed exits and new routes wait there too, and reach the module
  only in a copy the builder downloads.
- **The page works out a first layout from the exits**, so a module without a world file still gets a map.
- **It is a page of its own** (`world.html`), served by the same engine. The Landscaper's page keeps its name, address and
  behaviour, and never needs a world file.
- **No database is needed.** A server that has one, such as PostGIS, can load the world file and use it while the game runs.
- **The engine decides what a person may see.** On a team server, a builder without access to an area doesn't learn it exists.

## Where World fits

The World Builder is for making new things for the game without knowing the game's file formats: draw, drag or describe it, see the
result, get files that work. A person and an AI assistant use the same commands. It has four parts:

| Part | What is made there | State |
|---|---|---|
| **World** | How areas join up and where they are | This design |
| **Land** | An area's ground, water, plants and walls | The Landscaper, released |
| **Buildings** | Buildings, their wear and their insides | Placed and aged in the Landscaper today; no design of its own |
| **Characters** | Clothing, armour and animations, made once and fitted to every body | Clothing works in cleanmodels; carrying animations between bodies worked in a trial |

Each part works alone. The Landscaper is the Land part, and stays usable without the others.

### Characters

A key part of the World Builder, with a design of its own to come. A robe or an animation in this game is made again for each race, gender
and build, which stops most people from adding one. Here it is made once: every body shows it at once, and the builder corrects the
ones that look wrong.

- **Wear:** [cleanmodels](https://github.com/plenarius/cleanmodels) does this today. Its `variants` command fits a robe, cloak or armour part
  made for one body to the other races and phenotypes, and
  [cleanmodels-qt](https://github.com/plenarius/cleanmodels-qt) shows them in a grid with sliders. The World Builder uses that command and
  brings the grid into its own page.
- **Move:** start from one of the game's animations, a motion-capture clip or a still pose; drag a hand or foot and the limb follows. The
  animation is then carried over to each skeleton. This is new work, planned as a cleanmodels command beside `variants`.
- **Both together:** play the animation in the clothing, on every body. A robe that fits a standing body can go through the
  floor when it sits, and neither half alone shows it.
- **Creatures** come after the player bodies, by the same commands: an animation is offered to every model that shares its skeleton.
- **An assistant works in terms of the body:** "more leg movement", "plant the left foot", with the same commands as the handles.
  The person judges how it looks in motion.
- **Export** gives a hak, with new animations merged into the shared animation models the module already uses, and a script that plays
  them.

**The trial, 2026-12-30: carrying motion between bodies works.** Copying the joint angles alone puts a dwarf's hand up to 18 cm into the
ground and leaves a woman's hand short of her chin. Keeping each hand and foot at the same distance from what it was near (the floor, the
face, a thigh) fixed that with no posing by hand. The same step holds the front hand on a spear's shaft.

- Checked against every animation the game itself remade for the dwarves and the human woman: none of the sampled moments leaves a foot
  or hand more than 3 cm through the floor.
- Versions for the four main skeletons (human and dwarf, male and female) serve eleven of the twelve player bodies. The gnome woman
  borrows a skeleton far from her own size, so she needs her own version.
- Motion capture works as a source, and parts of two clips can be joined, such as a sword cut over a swimmer's kick.
- Filmed in the game: sitting on the ground on nine bodies, and a seated pose from motion capture on four.
- A weapon needs its own check. In one test, a twist left over from the original animation sent a trident's points over the target on eight
  of the twelve bodies. The builder must show the weapon in the hand and where it points at the moment of the hit.
- Fights must be judged in a fight. Out of combat the game showed a spear reversed. The length of a blow is a setting the builder can
  change and watch.
- Still to solve: robe skirts that ride up when the source has no movement for them, and which way a captured fighter is meant to face.

It shares no file with World, so neither waits for the other.

### What stays outside

Creatures' statistics, items, conversations, scripts and quests belong to a toolset such as
[Moonglow](https://github.com/jadzziaa/moonglow-toolset). The Landscaper edits some of these today; that stays as it is and doesn't
grow here.

## What there is today

- **nwn-bake reads the ways.** Its `module_info` answers every area with its size, kind and tileset, and every door and transition
  trigger with a `LinkedTo`: its position and the area it leads to.
- **nwn-bake draws the areas.** `area-iso` draws one from above or from a corner, with a matrix from game metres to pixels, so an exit
  can be marked on the picture. Its cache draws an area again only when it changed. Its app shows every area in a grid, follows an
  area's exits to the next one, and publishes both as web pages.
- **nwn-bake knows the walkable ground.** `area-3d` writes a floor file: the height and whether it can be walked, every 0.625 m.
- **A canvas** (`src/canvas.rs`) knows where its pieces sit beside each other. It holds at most 128 by 128 tiles and only land made in
  the Landscaper.
- **The editor's "Go to linked area"** (`js/arealinks.js`) opens the area a door leads to, among the builder's own areas only.

What is missing is where the areas are: nothing records how a module's areas lie beside each other, or where a place is in its world.

## The world file

One file per module, UTF-8 JSON, two-space indent, keys in a fixed order and one area per line, so a change to one area is a
one-line diff.

```json
{
  "format": "nwn-world",
  "version": 1,
  "name": "Example Isles",
  "planet": { "radius_km": 6371 },
  "places": {
    "northcoast": { "name": "North Coast", "pin": { "lat": 54.2, "lon": -12.5 }, "elevation": 12 }
  },
  "areas": {
    "harbour": { "place": "northcoast", "at": [0, 0] },
    "coastroad": { "place": "northcoast", "at": [160, 0], "z": 5 },
    "seacave": { "place": "northcoast", "at": [40, 20], "level": -1 },
    "tavern": { "inside": "harbour" }
  },
  "canvases": {
    "moors": { "place": "northcoast", "at": [480, 0] }
  },
  "ways": [
    { "from": "harbour", "to": "farisland", "kind": "ship", "note": "The captain's conversation" }
  ]
}
```

| Field | Meaning |
|---|---|
| `format`, `version` | `nwn-world` and a whole number. A higher version than the engine knows is refused, never guessed at |
| `planet` | Its radius. With it, every pin is a latitude and longitude; without it the world is flat and pins are kilometres |
| `places.<id>.pin` | `lat` and `lon` in degrees, or `x` (east) and `y` (north) in kilometres. Left out, the place isn't on the world map yet |
| `places.<id>.elevation` | The height of the place's zero above the sea, in metres. For climate; the Landscaper doesn't use it |
| `areas.<resref>` | Keyed by resref in lower case, because resrefs are unique in a module and tags are not |
| `areas.<resref>.at` | The area's south-west corner in metres from the place's pin: x east, y north, as in the game. May be negative |
| `areas.<resref>.z` | The height of the area's own zero in its place, in metres. 0 when left out |
| `areas.<resref>.level` | 0 is the surface (the default), below 0 is underground, above 0 is over it. The page shows one level at a time |
| `areas.<resref>.inside` | The area this one belongs to. It is listed there and has no spot of its own |
| `canvases.<name>.at` | Where a canvas's corner goes. Its pieces take their spots from the canvas, so moving a cut moves nothing here |
| `ways` | Links that only scripts make (ships, portals), which no program can read reliably from a script. `at` says where in the area it starts, `lands` where it ends, `who` takes you, `cost` (gold) and `ticket` what for. `kind` is `ship`, `portal`, `climb`, `passage`, `hidden` or a word of the builder's own |
| `regions.<id>` | A continent, kingdom or layer, with a `name`. An area's `region` names one; an inside area without its own has that of the area it belongs to |
| `areas.<resref>.pin` | The area's own spot on the world map, over its place's |
| `map` | A picture of the world to put the pins on: `image`, and the `north`, `south`, `west` and `east` its edges are at |
| `exits` | Changes to where an exit leads that the module doesn't have yet, see [Changing how areas join](#changing-how-areas-join) |
| `travel` | How the module makes its ships and portals: which variable on the captain or portal names a destination, which script the conversation runs and with which parameter, the price variables, the tickets, and in `keep` the variables a new one has from the one it looks like. Left out, the ready-made scripts are used |
| `routes` | New ship and portal routes the module doesn't have yet: who offers it (somebody placed, or one of `people`), what the player says, the waypoint they arrive at |
| `people` | New captains and portals: where they stand, name, price, whose look they copy. One without a route is dropped |
| `meant` | Findings somebody has looked at and left on purpose: `kind`, `area`, and its `tag` or `to` |

Rules:

- **No rotation.** The game has none for areas: north is north in each of them.
- **A place is flat.** Inside it, metres are metres and the planet's curve is ignored. The pin alone gives its sun and climate.
- **Gaps and overlaps are allowed.** Overlaps in one place and level are reported, not refused. Many modules have a town whose
  inside is larger than its spot on the countryside map.
- **No size, name, exit, tileset or height map** in the file. Those come from the module.
- **An entry whose area is gone is kept and reported**, so a renamed or lost area doesn't lose its spot without a word.
- **Unknown keys are kept on save**, in every object. A tool that adds its own starts them with `x-`.
- **Reserved for later:** `planned`, an area that doesn't exist yet, with its size. Version 1 keeps it and doesn't draw it.

### Where it is kept

| Setup | File |
|---|---|
| A module's source checkout (`LANDSCAPER_MODULE_REPO`) | `world.json` at its root, so it is versioned with the module |
| A module file on your own machine | `worlds/<module>.json` in the Landscaper's data folder |
| A team server | `worlds/<module>.json` beside the workspaces: one for the team, written by admins only |

Saving follows the areas' own rules: a save names the version it started from, a save from an older one is refused, and
the write is atomic with a `.bak`.

## The world graph

### In nwn-bake

`module_info` stays the one reader of a module's ways. Three things change there, for its own app as well:

- **A tag in two areas is reported.** Today the first area that has it is taken, without a word.
- **Only doors and waypoints count as a destination.** Today a trigger's tag does too.
- **A link says where it lands:** the position in the other area, which the layout below needs.

`to_area` keeps its meaning, so what reads it today still works. Finding the destinations becomes a function of its own, over a list
of areas, so the Landscaper can put a builder's working copies in place of the module's before it runs.

### In the Landscaper

`GET /api/world?module=<module>` adds the world file, the findings and the layout; `GET /api/world/modules` lists the modules there
are (the checkout, those in the user folder's `modules/`, and the game's own campaigns):

```json
{
  "module": "example.mod",
  "start": "harbour",
  "areas": { "harbour": { "name": "Harbour", "tiles": [16, 16], "size": [160, 160], "tileset": "ttr01", "kind": "surface" } },
  "ways": [{ "from": "harbour", "to": "coastroad", "kind": "trigger", "n": 0, "tag": "to_road", "linked_to": "from_harbour",
             "at": [158.0, 80.0], "lands": [3.0, 80.0] }],
  "findings": [{ "kind": "unresolved", "area": "harbour", "tag": "old_gate", "at": [20.0, 4.0], "text": "...", "note": false,
                 "meant": false }],
  "layout": {
    "at": { "harbour": [0, 0], "coastroad": [160, 0] },
    "groups": [{ "areas": ["harbour", "coastroad"], "kept": 0 }],
    "inside": { "tavern": "harbour" }, "unplaced": {}, "adrift": []
  },
  "world": { "format": "nwn-world", "version": 1 }
}
```

- `world` is the world file as it is kept, or null. The world file's own `ways` come after the module's, with `by`: `world`.
- `layout` has each group of areas that lie beside each other. A group's first `kept` areas are the world file's; the rest are
  worked out. `unplaced` says why an outdoor area has no spot, and `adrift` names the interiors no door leads to from outdoors.
- `note` marks a finding that is often meant, and `meant` one the world file says is.
- `changes` has the changes under `exits` that the module doesn't have yet: each with the tag it led to (`was`), the areas that tag is
  in (`had`), and, when it no longer fits, why (`stale`). A way that one changes has `changed`. `behind` names the areas whose working
  copy doesn't have them as they are now.
- `copies` has the builder's own working copy of each area that has one, as resref and name, and `version` the world file's version.
- `PUT /api/world?module=<module>&base=<version>` keeps a world file and answers the world as it is then; 409 when the file is no
  longer that version.
- `GET /api/world/pictures?module=<module>&size=<small, medium or large>&areas=<a>,<b>` answers a picture of each area from above, cut
  to its edges: null for one still being drawn. They are drawn a few at a time, the last asked for first, and kept until the area, its
  haks or nwn-bake's drawing changes.
- `GET /api/world/spots?module=<module>&area=<area>` answers an area's doors, waypoints and transitions: what an exit can start at or
  lead to.
- `POST /api/world/lead?module=<module>` takes an exit, the area it should lead to, where one arrives and the exit that should lead
  back, and answers the world file's `exits` with both made. It keeps nothing: the page saves them, so one undo takes back both.
- `POST /api/world/open?module=<module>&area=<area>` brings the builder's working copy up to the changes waiting.
- `POST /api/import?module=<module>&area=<area>&name=<name>` imports an area of any module listed, and notes which.

| Finding | When |
|---|---|
| `unresolved` | No door or waypoint has the tag |
| `ambiguous` | Doors or waypoints in more than one area have it |
| `wrong_kind` | `LinkedToFlags` says door and it is a waypoint, or the reverse. A note: the game follows the tag, but toolsets show it wrong |
| `case` | The tag matches only when upper and lower case are treated alike |
| `one_way` | A way leads there and none leads back. A note, as many are meant |
| `unreachable` | No way leads to the area from the module's starting area. A note: scripts may lead there |
| `overlap` | The world file lays the area partly over another in the same place and level |
| `unlisted` | The area has files, but the module's own list of areas leaves it out. A note: a script can load it |

What the files say is read again when one of them has changed. Reading a module's scripts for destinations is left
out: each module writes its own, and `ways` covers them.

### A large module

Tried on a module of 1,344 areas with 56 haks. What it took:

- **What the files say is kept** by the module's stamp: reading takes 15 to 20 seconds the first time and none after. Working out the
  layout and findings from it takes 0.05 seconds, so it is done again after every edit.
- **It opens on the world map**, and the laid-out areas are in a block for each region, with a choice of one region.
- **Pictures in three sizes.** All 664 outdoor areas at full size would take gigabytes in the browser. The smallest come many to a request.
- **Only what is in view is drawn**, lines only between areas in view, and a name only where it covers no other.

## The first layout

If an outdoor exit is within 15 m of an area's east edge and lands within 15 m of the next area's west edge, the two sit side by
side, and the two points say how far along. The same goes for the other three pairs of edges.

A trial on 2026-12-30 with five chapters of the game's own campaigns:

| Module | Areas | Outdoor | Exits to another area | With an interior at either end | Outdoor areas placed |
|---|---|---|---|---|---|
| `Chapter1.nwm` | 113 | 11 | 243 | 225 | 6 |
| `Chapter2.nwm` | 79 | 16 | 169 | 142 | 11 |
| `Chapter3.nwm` | 46 | 14 | 96 | 76 | 10 |
| `XP1-Chapter 1.nwm` | 39 | 7 | 76 | 66 | 4 |
| `XP2_Chapter2.nwm` | 53 | 14 | 84 | 78 | 0 |

So the exits place half of the outdoor areas (31 of 62), and 88% of the exits involve an interior. Three things follow:

- **Areas that join edge to edge make a suggested place**, without a pin: exits say what is next door, not where on the planet.
- **Interiors don't go on the map by default.** Each is listed inside the outdoor area it is reached from by the fewest doors. One
  reached equally from two is listed under the first by resref, until the world file says otherwise.
- **What can't be placed is shown beside the map, joined by its links**, never at a made-up spot. In `Chapter2.nwm` two
  of them would have overlapped another area and one loop of exits didn't close; those stay unplaced and the page says why.

A spot in the world file always wins over a worked-out one, and worked-out spots are drawn with a dashed outline.

## The World page

```text
+--------------------------------------------------------------------------+
| World   Example Isles   [Place: North Coast v]  [Level: 0 v]  [ Find... ] |
+----------------------------------------------------+---------------------+
|                                                    | Harbour             |
|   +---------+---------+                            | harbour, 16 x 16    |
|   | Harbour |  Coast  |     . . . . . .            | Leads to:           |
|   |      o--+--  Road |     . Moors   .            |   Coast Road (gate) |
|   +---------+---------+     . . . . . .            |   Tavern (door)     |
|                                                    | Inside: Tavern      |
|                                                    | 1 broken exit       |
|                                                    | [Open in Landscaper]|
+----------------------------------------------------+---------------------+
| Not placed yet: Old Mine, Far Island               | Findings (3)        |
+--------------------------------------------------------------------------+
```

- **A place:** pan, zoom, areas at true size with their names, their exits and nwn-bake's picture of each from above. A picture is
  drawn in the background; until it is there, the area is an outline.
- **The world:** zoomed out past a place, its pin, with the other places' pins and the ways between them.
- **Choosing an area** shows its size, ways in and out, what is inside it and its broken exits.
- **Open in Landscaper** opens the builder's working copy. For an area that is only in the module, the button says **Import into
  the Landscaper...** and leads to the import that exists today, with its choices. Nothing is imported by a click on the map.
- **Findings** lists every broken exit; choosing one goes to it on the map.
- **Find** takes a name, resref or tag.
- **Everything works from the keyboard:** the areas are also a list, in the same order as the map's.
- **In the Landscaper**, one new entry, **File → World map**. It uses the same save-first checks as "Go to linked area".

It is plain JavaScript drawing SVG, like the rest of the editor, with no build step. The map doesn't load three.js.
The editor needs one addition: opening an area by address (`/?area=<name>`), which today only the browser demo has.

### Changing how areas join

A builder chooses an exit, the area it should lead to, and where one arrives there: a door, a waypoint, or a spot on the ground. One
join changes two areas: the exit in one, the landing and usually the way back in the other. So:

- A change waits in the world file, under `exits`, and undo takes back both sides at once. The module is never written. The map shows
  the change straight away, in a colour of its own.
- One entry: the exit (`area`, `kind`, `n` in its list, `tag`, `at`), where it leads (`into`, `to`, `target` door or waypoint, `lands`),
  and for a new arrival point `new` (`at`, `z`, `face`).
- An exit is found again by its place in the list, or by tag and position if that moved. If neither fits, the change is reported as no
  longer fitting and does nothing. A change the module already has is left out.
- A landing whose tag something else shares gets a new waypoint beside it, as the game finds a landing by its tag alone.
- The way back lands at the exit it belongs to: at the door itself, at a waypoint within 12 m of the transition, or at a new one.
- A new arrival point goes on walkable ground, with room around it and outside every transition; a spot without any is refused.
- The changes reach the builder in two ways: the download ([One download](#one-download)), and the builder's Landscaper copies, which
  get them when they are opened from the map. In a copy only those exits and their arrival points change, as the editor's own edits. A
  change put back on the map comes out of the copy again, unless the builder has set that exit to something else in the editor since.
- An exit with a script of its own gets a warning: the script may send the player elsewhere.
- Not covered yet: drawing a new transition. Only a door or transition that is there already can be led elsewhere.
- Export and review name both areas, since one without the other leaves a broken exit.

### New ship and portal routes

A route is one variable on the captain or portal and one line in their conversation. Everybody who shares that conversation gets
both; if somebody in another area shares it, the route is refused. A portal with a single destination is moved instead. New
captains and portals get a conversation of their own. Like exits, routes wait in the world file and reach the module only in the
downloaded copy; once they are found in the module they stop counting as changes. A Landscaper copy can't take them, and the page
says so where the copy is opened: the Landscaper keeps the placed objects it imported as they are. It does get the new arrival points.

- An entry of `routes` has an `id`, a `mode` (`ship` or `portal`), the area it leaves (`area`), the area it leads to (`into`), the tag
  and the spot it lands at (`to`, `lands`), what the player says (`says`), and either `who` (somebody placed: `kind`, `n`, `tag`, `at`,
  found again as an exit is) or `person` (an `id` of `people`). A new arrival point is in `new`, as with exits.
- The price belongs to the captain or portal, so a new route by one that is there already costs what the others cost.
- A new captain or portal stands on walkable ground, 2.2 m or more from where anybody arrives.
- The ready-made scripts are `wb_travel` (takes the gold and the ticket, then the player there) and `wb_canpay`. A copy gets them only
  when it needs them and hasn't got them.
- `landscaper world <module> --copy <file>` writes a copy of a module with the waiting exits and routes in it, without the areas
  worked on in the Landscaper.

### One download

Reshaping an area in the Landscaper and changing its exits on the map must not give two versions of the same area. So the page
has one download, holding everything that differs from the module:

- **An area with work in the Landscaper** goes in as its export makes it, with the exits and arrival points changed on the map in it.
- **An area changed only on the map** goes in as the module has it, with only those entries different.
- Before it is made, the page lists what goes in, and an area worked on can be left out. An area whose export has an error is named and
  left out, never put in half done.
- **Both sides of a join go in, or neither.** When an area is left out, so are the exits and routes with an end in it: those keep what
  the module has. The page names them, and they stay waiting in the world file.

What is made is a module file of its own, `<module>_world.mod` in the modules folder, with the haks the exports need in the hak folder
as any export puts them. The download is a zip of both, laid out as those folders are, for another machine. A file by that name that was
not made here, or was changed since, is not written over.

- The exports go into a copy of the module first, without what the map changed in them. The map's changes are then worked out against
  that copy, so a door that was moved in the editor is found, and one taken out is named as no longer fitting.
- Arrival points, new captains and portals, and the start of the module are put on the ground as it is now. Where nobody can stand any
  more, the route or the join stays out and is named.
- An exit that was led somewhere else in the editor keeps what the editor has.
- A blueprint or script an export brings is added when the module has none by that name. Otherwise the module's stays, and the page
  says so.
- New captains and portals go in here, also in an area worked on, though a Landscaper copy can't show them.
- An export of an area that hasn't changed since is used again.
- The copy opens on the map arranged as the module is. What was left out waits for the module, not for the copy.
- A module that is a folder of sources, not a file, can't be copied yet.

The engine answers `GET /api/world/make?module=<module>` with what would go in, `POST` with `&areas=<a>,<b>` (the areas to take from the
Landscaper) makes it as an export job, and `GET /api/world/download?module=<module>` answers the zip.

## A world that is running

The world file is enough for a builder. A persistent world with a database can use the same file while the game runs. PostGIS, the
map and shape extension of Postgres, holds it without changing it:

| From | As | What a server can work out |
|---|---|---|
| A place's pin and elevation | A point on the globe | The sun's height, seasons, climate, weather that moves across the map |
| An area's spot, with its size from the graph | A rectangle in its place's metres | What is next door, distances |
| The ways | Edges between areas | Routes for travellers, areas nothing reaches |
| nwn-bake's floor file | The ground that can be walked | Walking distance from each way in to each way out |

- **One side is the master.** Either the file is loaded into the database, or the database writes the file. A server that edits
  both would have two worlds.
- **What happens in play stays in the database:** weather, visits, paths players take, where creatures get stuck. The World page may
  show such a layer later, from the server that has it. It never enters the file.
- **The Landscaper contains no database code for this.** The file and the graph are what it offers; tables, weather and routes belong to
  the server.

## Who sees what

On your own machine there is one user, who sees the whole module.

On a team server a module's layout is protected ([TEAM-SERVER.md](TEAM-SERVER.md)), so the engine cuts the answer down before sending
it:

- **Admins** get the whole graph.
- **A builder** gets their own areas and those assigned to them. A way to any other area arrives as "another area", without its
  name, resref, size, spot or picture. Findings, `world` and `layout` are cut the same way.

The server holds no copy of the module, so the graph comes from the review service: a new optional route, `GET /api/v1/world`, in
[REVIEW-SERVICE.md](REVIEW-SERVICE.md). A service without it means no World page there. The service can add its own `ways`, so a
team that knows how its scripts work can supply them without that knowledge entering this repository. It can also send the
world file, when the team's database is the master.

## What is taken from the World Builder proposal

ajh's review branches on the [ajh-finux fork](https://github.com/ajh-finux/nwn-landscaper-web) proposed Atlas and GIS, and this
design starts from their idea of one page above the Landscaper. Its Atlas is the world here, and its region is a place:

| `finux-procedural-map` version 1 | Here | Why |
|---|---|---|
| Metres, x east, y north, south-west corner, no rotation | The same | It is the game's own frame |
| A region with an index of areas | A place, with several in one file | One file per module |
| Each area on a cell of a fixed grid | Any spot in metres | Areas are 3 to 32 tiles a side, and canvas pieces vary |
| Overlaps refused | Reported | Existing modules have them |
| Heights, roads and layers in the file | Not in the file | They belong to each area; a second copy would drift |

A converter from its region index to `areas` is small, and worth writing if maps made with it should be kept. The file above is the
piece to agree on first, since both tools and any server read it. The branches' other tools have their part too: Architect in
Buildings, its brushes in Land. The Texture Foundry serves all four parts.

## Steps

Each step is a pull request or a few, and the Landscaper works the same without it. Steps 1 to 5 make the first release, for a module
on your own machine; the page is offered in the menu only when they are all in.

1. **The graph.** The three changes in nwn-bake and a release of it, then `/api/world` and a `landscaper world <module>` command that
   prints the same JSON. Done when the counts for the five modules above come out the same and each kind of finding has a test. What
   the files of a large module say is kept on disk, as reading it takes 15 to 20 seconds.
2. **The World page: map, find, open and arrange.** Pictures, details, findings, import, and saving the world file. Done when a browser
   test opens `Chapter2.nwm`, joins two areas, reopens it, and lands in one in the Landscaper.
3. **Where exits lead,** with both areas changed together.
4. **Ship and portal routes.** Done: a captain and a portal made in a copy of a stock module took a player there in the game.
5. **One download,** with the areas worked on in the Landscaper in it. Done when a test joins two areas, works on one in the Landscaper,
   downloads, and finds both sides in the module read back; and when one area's export fails, finds neither side changed and both waiting.
6. **Team servers.** The review service's route and the cut-down answer, with a test that a builder's answer contains no name of an area
   they weren't given. Until then a team server doesn't offer the page.

After these: drawing and moving transitions. Then, each with a design of its own: planned areas and "make this area" from the map, a
road or river drawn across several areas (sent to each as the Landscaper's own commands), and layers from a running server.

## Not part of this

- Renaming the repositories or the app. That waits until World has shipped.
- Heights across areas and importing real-world maps.
- The Characters part, beyond its outline above.
- Conversations, quests, live players and AI characters.
- Weather, routes and tables: a server's own work.
- Any change to the Landscaper's own files, area format or export.
