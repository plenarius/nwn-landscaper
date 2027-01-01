# The team server

`landscaper serve --team` runs the Landscaper for several people at once: each signs in through a proxy, gets a workspace of
their own, and can be limited to the existing areas they are given. Setting it up is in [SELF-HOSTING.md](SELF-HOSTING.md) and
every setting is in [CONFIGURATION.md](CONFIGURATION.md); this page is how it behaves.

## What it protects

A module's source (every area's layout, scripts, blueprints, conversations) is a team's work. The team server lets builders build
without holding all of it:

- **Not protected, because it is public anyway:** the game's own content and the haks players download (models, textures,
  tilesets, tables). The Landscaper's model and texture routes serve those.
- **Protected:** the module. A builder can start any new area, but can only import an *existing* area of the module when an admin has
  assigned it to them, and the server never holds a copy of the module when a review service is configured (below).
- **Not prevented:** a builder who is assigned an area sees that area. The aim is that each person sees what they need, with a
  record of it (audit log, hidden mark). The same goes for whoever the owner invites to edit an area live (see "Invites").

## Game files

The server reads the game from `NWN_ROOT` (the install: the key and bif files, `lang/<language>/data/dialog.tlk`, `ovr/nwscript.nss`)
and the module's haks and talk table from `NWN_HOME` (`hak/`, `tlk/`). Both can be mounted read-only; builders' exports go to their
own workspace, never there. Two things are worth knowing:

- Script checks compile against `ovr/nwscript.nss`, and names come from `dialog.tlk`. An install that is older than the one your game
  server runs, or lacks functions your module adds to `nwscript.nss`, makes the check reject scripts the game accepts. Keep the
  server's copy of the game the same as the one your module is built against.
- `NWN_HOME` only needs the haks and the talk table. A whole server folder (vault, database) mounted there works but is not needed.

## Identity and workspaces

- The server trusts the sign-in proxy's headers for who is asking and never a name the browser sends. Header names are
  configurable (`LANDSCAPER_AUTH`). A request must also carry `LANDSCAPER_PROXY_SECRET` in `X-Landscaper-Proxy`, so
  nothing that bypasses the proxy is answered. A request with no user is 401, a user outside the allowed groups 403.
- A team server doesn't start without a proxy secret of at least 16 characters (and not the example's `change-me`). Where
  nothing but the proxy can reach it, `--insecure` (or `LANDSCAPER_INSECURE=1`) lets it run without one.
- Each person has `workspaces/<user>/{areas,exports,nwn,blueprints,scripts,uploads,deleted}` under the data folder. `nwn/` stands in for
  the game's user folder (their own `hak/` and `modules/`), so exports never touch the game's. User names are cleaned to
  `[a-z0-9._-]`, upper case folded to lower: `Alice` and `alice` are one person with one workspace, so the sign-in proxy
  must not give two people names that differ only in case.
- **Admins** (`LANDSCAPER_ADMIN_GROUPS`, `LANDSCAPER_ADMIN_USERS`) can look at anyone's workspace: a cookie (`ls_as`, HttpOnly,
  SameSite=Strict) that applies only to reads, so the editor is read-only there (no autosave, export, check or import) with a
  "Back to mine" button. The engine holds that too: while the cookie names another workspace, it answers 403 ("`<user>`'s
  workspace is read-only here: nothing was changed") to every request but reads (`GET`, `HEAD`), going back (`POST
  /api/view-as`), checking paths (`POST /api/check`, `POST /api/canvas-check`) and inviting to that workspace's areas (`POST
  /api/invites`, `/api/invites/revoke`, which change the team's invites, not the workspace) and handing an area over (`POST
  /api/areas/handover`, which names its owner), whatever client sends it. Admins also read
  the activity log, manage assignments, and may write scripts.

## Requests from other sites

Before it looks at who is asking, the server (team or not) refuses with 403 and `{"error": "refused: ..."}` (the reason):

- a request whose `Host` isn't the server's: on your own machine `127.0.0.1:<port>`, `localhost:<port>` or `[::1]:<port>`; on a
  team server those and the names in `LANDSCAPER_PUBLIC_HOST`. This stops DNS rebinding (a page that points its own name at the
  server to read its answers). A team server without `LANDSCAPER_PUBLIC_HOST` warns at start and answers any name;
- an API request (`/api/...`) without the header `X-Landscaper: 1`. The editor sends it with every call; a page on another site
  can't add it without the browser asking the server first (CORS), and the server never agrees. The pictures the editor loads as
  images (`/api/texture/`, `/api/import/`, `/api/import-file/`, `/api/preview-icon/`, a preview's `/tex/`) are read without it.
  A script or tool that calls the API sends it too (`curl -H 'X-Landscaper: 1' ...`);
- a request that changes something (not GET) with an `Origin` that isn't the server's own (its `Host`, the proxy's
  `X-Forwarded-Host`, or a name in `LANDSCAPER_PUBLIC_HOST`);
- an API request, or one that changes something, marked `Sec-Fetch-Site: cross-site` by the browser.

Every answer (the page, its files, API answers, refusals) carries:

- `Content-Security-Policy`: the editor's own policy, read from the `<meta http-equiv="Content-Security-Policy">` in its
  `index.html` (so that tag is the one place to change it), with `frame-ancestors 'none'` added. An editor without such a tag
  gets only `frame-ancestors 'none'`.
- `X-Frame-Options: DENY`, for browsers too old for `frame-ancestors`, and `X-Content-Type-Options: nosniff`.

A proxy in front must pass these through and not replace them: the policy names the page's import map by its hash, so a policy
of the proxy's own stops the page loading. To give the proxy's own answers (a sign-in prompt, an error while the engine is down)
the same protection, set them only where the answer has none, as `deploy/self-host/Caddyfile.example` does with Caddy's `?`
form (`header ?X-Frame-Options DENY`).

The engine gzips a JSON answer of 8 KB or more (a model, a bridge) when the request's `Accept-Encoding` allows it, and sends the
editor a texture at most 1024 pixels a side (the game and exports keep it whole). A proxy needn't compress again; one that does
must pass an answer that already has a `Content-Encoding` through as it is.

Names that become file names (an area's, a blueprint's, a script's, a file's) are checked before anything is read or written: an
area's name is 1 to 9 lower case letters, digits or `_`; anything else (`../`, a slash or backslash, NUL) is refused.

## Assignments

An *assignment* is: this person may import and rework this existing area (with an optional end date and a note). Stored in
`assignments.json` beside the workspaces. A file that doesn't parse (a hand edit, a damaged restore) stops the server at start,
and is never read as empty or written over: until it is fixed, every route that needs assignments answers an error naming it.
`markers.json` is treated the same.

- Default deny. Import, re-import, export and check are checked on the server for anything that is an existing area of the
  module; a new area may not reuse an existing area's resref or tag, unless it is that area's resref and the builder is
  assigned that area (their own new area once it is published, or one they are replacing). Saving the editor's copy
  (`/api/save`) is not checked against the assignment: the copy stays in the builder's own workspace, and nothing built from
  it leaves without an export.
- Admins grant and revoke: `POST /api/assignments?user=&area=[&days=][&note=]`, `POST /api/assignments/revoke?user=&area=`,
  `GET /api/assignments` (admins see all, a builder their own). `days` is a whole number from 1 to 36,525 (100 years); without it,
  or 0, the grant has no end.
- Searching for areas to import (`GET /api/import-sources?q=`) is limited for builders: three letters or more, at most 25
  results, only name, tag, tileset, size and whether it is theirs (no paths or layout). Imports are by area name, never by file path.
- Revoking removes what was built from the area (the kept original, its pictures and objects, the build folder, the hak) and
  refuses further check, export and re-import of it, including of a renamed copy. The builder's saved editor copy stays. An
  import that another of the builder's assignments still covers stays (revoking `bay1` from someone who also holds `*`, or `*`
  from someone who also holds `bay1`), and a revoke that ends nothing removes nothing.
- A new area's name is checked against the module's area list. See "While the review service is down" below for when that list
  isn't available.
- A builder can also upload their own `.mod` or `.erf` and import areas from it. Those are theirs and need no assignment, but their
  names may not collide with the module's. A file is at most 150 MB, a workspace keeps at most 20 files and 500 MB of them, and
  uploads take turns: one at a time per builder, four at once in all (more answer 429).
- **A workspace has a disk quota:** at most 100 areas (working copies, exports and imports, by name; a canvas counts as one) and
  5 GB, its uploads aside (`LANDSCAPER_WORKSPACE_GB` sets another size, in whole GB; the start's log says the one in use).
  A save, import, export or check that would go over is answered 413 and writes nothing. A builder makes room by deleting areas
  they no longer need (see "Deleted areas" below). Of the copies kept when a save replaces another area of the same name
  (`<name>.json.replaced-<Unix seconds>`), the newest 3 stay, and so do the newest 3 deleted copies of each name; both count
  towards that size, so a workspace full of them needs an admin to clear `workspaces/<user>/deleted/`.
- **Answers name files as the builder knows them:** relative to their workspace (`exports/.check/cave_nwn/cave.mod`), never
  by the server's path; errors read `your workspace`, `<data>`, `<module>` or `<game>` where the server's folders were. The
  server's log keeps the whole paths.

### Deleted areas

A builder deletes the area open in the editor with **File, Delete area** (`DELETE /api/area?name=<name>&base=<version>`). On a
team server it works only in their own workspace: never in an admin's read-only view of another (403), and not on an area
whose assignment has ended (403, as an export). It is refused with 409 while another of their areas uses its import (its
ground or objects; the answer's `used_by` names them), and when the area was saved since the version the editor holds (see
"Requests and concurrency").

- **Set aside, for an admin to bring back:** the working copy (`areas/<name>.json`, with its underlay picture
  `areas/<name>.underlay` and its edit history `areas/<name>.history/`) and the import (`exports/<name>.import/`
  and its picture `exports/<name>.import.view.png`), moved as they are into `workspaces/<user>/deleted/<name>-<Unix seconds>/`,
  under the same `areas/` and `exports/` folders. The newest 3 deleted copies of each name stay.
- **Removed, since an export makes them again:** the copy before the last save (`<name>.json.bak`), the last export
  (`exports/<name>.json`, `.f32`, `.materials`), its build folder from an older engine (`exports/<name>_nwn/`) and what the editor's Check left
  (`exports/.check/<name>.*`).
- **Kept as they are:** the installed module (`nwn/modules/<module>.mod`) and the area's hak (`nwn/hak/<name>.hak`). The
  module is the builder's own work and may hold other areas, and it needs the hak to load this one. Assignments stay too: they
  give a production area, not one copy of it, so the builder can import it again.

The name is free at once: a new area or an import may take it, and it no longer counts towards the 100 areas.

To bring an area back, as an admin on the server, move its files back into the workspace while no area of that name is there
(rename the builder's new one first if there is). In the container the data folder is `/data/landscaper`:

```sh
cd /data/landscaper/workspaces/bob/deleted/town-1763500000
mv areas/town.json ../../areas/
mv exports/* ../../exports/
```

The builder then opens it and exports it, which builds its export again. An area that had no working copy (imported, never
changed) comes back with its import alone: the builder imports it again from the Open list (**Re-import**). On your own
machine the same folder is `deleted/` in the data folder (`~/.local/share/landscaper/deleted/`), and every deleted copy stays
until you remove it.

### Handing an area over

An area's owner, or an admin for anyone's, hands it over to another builder with **File, Hand over…** (`POST
/api/areas/handover?area=<name>&to=<user>[&owner=<user>][&dry=1]`; `owner` defaults to the one asking, and only an admin may
name another). It is a move: from then on the area is the new owner's alone, to edit, export, package and publish, and the old
owner no longer has it. An admin's read-only view of a workspace allows it, since the route names the owner itself. `dry=1`
answers what would move without moving it (the editor's confirmation shows that).

- **Moved,** to the same places in the new workspace, as export and publish read them: the working copy (`areas/<name>.json`,
  its `.bak`, underlay pictures and edit history), every entry of `exports/` named `<name>.<anything>` (the last export's header, heights and
  paint, the import `<name>.import/` with its `source.json`, which makes a publish a rework, the import's pictures, the toolset
  round trip's files), the hak `nwn/hak/<name>.hak` (with the header, it makes the export id a publish sends, so the new owner
  can publish the export as it is) and the module the export installed (`nwn/modules/<module>.mod`, which publish reads the area
  from). The module is copied instead when other areas of the old workspace are exported into it.
- **Copied,** being the old owner's other areas' too: the other imports the area paints or places from, the builder's own
  blueprints, conversations and scripts it names (what Publish sends with it), the uploaded file its import came from, and the
  texture library's and skies' haks (`ls_textures.hak`, `ls_skies.hak`) when the new workspace has none or older ones.
- **The old owner's copy** goes to their `deleted/<name>-<Unix seconds>/` as a delete leaves one (working copy, underlay, import
  and its picture), with `handed-over.json` saying to whom, by whom and when. What only the old owner's Check left is removed.
- **Assignments:** an area imported from the module needs its assignment to export and publish. The new owner is given one of
  each module area it is built from (its own import, and the imports it uses), ending when the old owner's does, so a rework
  publish still works; none is given when they hold one already. An owner whose assignment has ended can't hand the area over
  (403, as an export is refused). An admin can, and the new owner's assignment then has no end. The old owner's assignments
  stay: they give the production area, not this copy.
- **Refused, with nothing changed:** the new owner has an area, import or canvas of that name, or another file the area would
  take (`exports/<name>.*`, `nwn/hak/<name>.hak`, the module, a blueprint or script of the same name with other contents) (409,
  `exists` for the name); the area is in a live session (409, `live`); someone other than the new owner is invited to it (409,
  `invited` names them: revoke their invites first); other areas of the old workspace use its import (409, `used_by`); an
  export of it is under way, or it is being published or tried on dev (409); the new workspace has no room (413). A publish
  that starts while a hand-over runs is refused. The new owner's own invite to the area ends with the hand-over.
- **Who it came from:** `exports/<name>.handover.json` lists every earlier owner, earliest first, and moves on with the area.
  Publish, module publish and Try on dev send the list (`handed_from`): the review service publishes a live area its Forge made
  again as a rework only for the builder whose Forge published its tiles, and takes those of the earlier owners as the new
  owner's. A delete sets the list aside with the area, so a new area of that name starts with none.
- **The activity log** records `handover` with who handed which area from whom to whom, and what moved, and sends a notice
  where `LANDSCAPER_DISCORD_WEBHOOK` is set.
- A save from a tab the old owner still has open is refused (409, saved since), since the copy it started from is gone.
  Versions saved to Gitea (`build/<user>/<name>`) stay under the old owner's name; the new owner's start afresh.

### While the review service is down

The team server keeps the module's area list, its references and its hak list ten minutes, and the last area list that arrived
also on disk, in `review-areas.json` beside `assignments.json` (written in one step whenever a new list differs from it, read at
start). When the service stops answering:

- **Builders carry on with what they have:** opening, painting and saving areas, exporting, checking and testing them, and
  searching and creating areas against the last area list there was, from before a restart too. The server asks the service
  again at most once every 30 seconds, and each failed ask takes at most 15 seconds.
- **What needs the service itself fails with its reason:** importing a module area (its ARE and GIT come from the service),
  the skeleton module's blueprints and scripts, previews of its creatures, and publishing.
- **The reference checks** (scripts, conversations, tags an area refers to) are skipped while the service has never answered
  since the server started.
- **With no area list at all** (a new server, or `review-areas.json` removed, before the service first answers), saving a new
  area, exporting, checking and importing are refused with "the module's area list isn't available": a new area's name can't
  be checked against the module's.

## Invites

An *invite* lets a named team user edit one area of someone else's workspace with its owner, live, through the area's live
session ([DESIGN-shared-editing.md](DESIGN-shared-editing.md), [the handbook](handbook/share-live.md#invite-others-on-a-team-server)).
The owner of the area invites, and so may an admin, to anyone's. Stored in `invites.json` beside `assignments.json`, one row
each (owner, area, user, who invited, when, the end if any, when and by whom revoked), and treated the same way: a file that
doesn't parse stops the server at start and is never read as empty or written over.

| Request | Who | Answer |
|---|---|---|
| `GET /api/invites?area=&owner=` | the owner; an admin for anyone (all, without `owner`) | `{ invites: [{ owner, area, user, by, by_admin, at, expires_at, revoked_at, revoked_by, active }] }` |
| `POST /api/invites?area=&user=[&hours=][&owner=]` | the owner, or an admin | the invite; an active one is renewed |
| `POST /api/invites/revoke?area=&user=[&owner=]` | the owner, or an admin | `{ ended, removed }` |
| `GET /api/invites/shared` | anyone | `{ shared: [...] }`: the invites that let me in, each with `live` |
| `GET /api/invites/people` | anyone | `{ people: [...] }`: the sign-in names with a workspace, to pick from |

`owner` defaults to the one asking; only an admin may name another. `hours` is a whole number from 1 to 8,760 (a year);
without it, or 0, the invite runs until revoked. The area must be a single area of the owner's (a canvas can't be shared
live), and the user can't be its owner. An invite to an area that is deleted, or replaced by a new area of its name, ends.

### What an invitee may do

An invitee's editor sends `in=<owner>` with every request for the shared area. One function checks such a request before any
route sees it (`src/serve/invites.rs`, `guest_request`), and every rule below is decided there:

- **The area's live session:** every `/api/session` route for an area an active invite names: join, leave, commands, reports,
  the stream, and the snapshot the session saves (the session's save stays the only writer of the area).
- **What the editor reads to show that area:** the area (`GET /api/area`), its underlay (`GET /api/underlay`), the objects
  placed in the toolset (`GET /api/toolset-objects`), and its import's and those of the imports its paint and objects use:
  originals (`/api/originals`), pictures (`/api/import/`, `/api/import-file/`) and standing models (`/api/model/@import:...`).
  Each in the owner's workspace.
- **The game's own content,** read as the invitee in their own workspace, never the owner's: `/api/me`, the game's models and
  textures, placeables, blueprints, skies, the particle pack, the review service's previews, and the editor's files.
- **Nothing else.** Any other route with `in=` is refused with 403 and logged: the owner's area list and other areas, save,
  delete, export, check, publish, package, try on dev, save version, re-import, import, picking a texture, changing the
  underlay, scripts, the owner's own blueprints, uploads, canvases, links and doors of the owner's areas, invites, the audit log
  and admin routes. Someone with no active invite from that owner is refused everything (`you aren't invited ...`).
- **In the owner's workspace an invitee is never an admin,** whoever they are: their invite is all they bring there.

Why one place: the routes were written for one person in their own workspace, and each checks only that person's
assignments. Spreading invite checks across them would leave any route that forgets one open to every invitee; one check before
every route, with an explicit list of what it lets through, refuses a new route until someone decides it belongs on the list.
The list holds only reads an editor needs to draw the area, because the session already is the only way the area changes, and
the area's export, its publish and its history are its owner's.

Revoking an invite takes the invitee's editors out of the area's live session at once: their stream ends with a `removed`
event that says why, and their next request is refused with `"ended": true`, which the editor reads as the end of the session
rather than a refusal of one change. An invite that runs out is found the same way by the invitee's stream, which checks at
each ping (every 5 s at most).

### Invites and assignments

An area imported from the module (or one using such an import's ground or objects) needs the owner's assignment of that
module area. The reading here is the safe one: an invite gives no more than the owner holds, and gives the invitee nothing
of their own.

- The invitee needs no assignment: the owner's covers the area, and the invitee works in the owner's workspace, where nothing
  leaves without the owner's own export.
- An owner's invite stands only while the owner's assignment does. Inviting is refused without it, and when it ends, every
  request of the invitee's is refused (`"ended": true`), the stream included at its next reconnect.
- An admin's invite stands without the owner's assignment: an admin could assign the area outright.
- The invite gives the invitee no assignment: they still can't import the area into their own workspace.

A canvas ([the design](DESIGN-canvas-cut.md), [the handbook](handbook/canvases.md)) is one more item of a builder's workspace,
next to their areas: `workspaces/<user>/canvases/<name>/`, a header (`canvas.json`) and its ground in blocks of 16 by 16 tiles.

- **The same rules as an area.** It counts as one item, by its size on disk, against the quota; an admin viewing another
  workspace reads it without changing it. Its name (1 to 7 characters) can't be an area's or a canvas's in the workspace, nor
  an existing area's of the module.
- **Assignments:** making, saving, checking and exporting a canvas need the builder's assignment of every existing area it is
  built from (the imports its paint and objects use), and of every existing area a piece is named like, since its publish would
  replace that area.
- **Make a canvas from this area** names the first piece as the area, so a canvas made from an assigned area needs that
  assignment to stand, as the area does; the area's working copy is not changed.
- **Saves** send the header and only the blocks that changed, each with the version it started from, up to 72 MB a save (a
  whole 128 by 128 canvas, and a header holding a sea as large). A save is refused whole (409) when another tab saved any
  of them since. A block file that is damaged stops whatever needs it, names the file, and is never written over.
- **Export and check** (`POST /api/canvas-export`, `POST /api/canvas-check`) build each piece into one module named after the
  canvas, in the builder's `nwn/`, as an area's export does, and take turns with the other heavy jobs.
- **Publish, Package and Try on dev** (`/api/canvas-publish`, `/api/canvas-package`, `/api/canvas-trial`) send the pieces
  together as one `publish-module` request, under the same assignment checks; Publish sends the pieces changed since the last
  publish unless others are named. The editor's Publish dialog for a canvas offers all three.

## Area files

An *area file* (`<name>.lsarea`) carries one area from the Landscaper on a builder's own computer to a team server, or the other
way, with what the area needs to open there. File, Save area file makes it (`GET /api/area-file?name=`); File, Open area file
opens it (`POST /api/area-file?[as=][&replace=1]`, also a plain area JSON, as the browser's Download area saves). It is a zip of
`manifest.json`, `area.json` (as the editor saves it), `textures/<id>.png`, the underlay picture, and the builder's own blueprints,
conversations and scripts the area names (`src/areafile.rs`).

- **Opening checks what the routes that make the same things one by one check,** all before anything is written: the name
  (1 to 9 lower case letters, digits or `_`; a name taken is 409 with a free one to offer, and `replace=1` takes it), the name of
  an existing area of the module (403, as for a new area), the assignment of every existing area of the module the area was
  imported from (403 without it), the workspace's quota (413), and a live session on the area (409). A file larger than
  128 MB, unpacking to more than 192 MB, or holding a name outside the list above is refused (400) and writes nothing; no name in a
  file is ever made into a path as it is.
- **Imports don't travel.** An import's original and pictures are 40 to 700 MB: the file names each import and the area it came
  from, and the opening Landscaper imports that area again, with the assignment a builder needs for it. One that can't (the file
  it came from was the builder's upload, or the module hasn't the area) is said in the notes, and the ground painted from it is
  missing until it is imported again.
- **Textures travel, but the starter set's.** The file leaves out a starter texture made from the game; one the opening
  library lacks (a library built before it, or curated) is made there from the game as the starter set makes it, and logged
  (`texture_starter`). With no game's files to make it from, the notes name it. A texture the library has with the same id and
  picture is used as it is. Any other is added to the *team's* library in the palette group "Brought in", never over an
  existing id (it gets a new one, and the area is painted with that). The library is the whole team's, so a brought texture
  records who brought it and with which area, is logged (`texture_brought`), and an admin takes it out again, one at a time,
  in Get more textures (`POST /api/textures/brought/remove?id=`), refused while an area paints with it.
- **The builder's own blueprints, conversations and scripts** are added where the workspace has none of that name and neither the
  module nor the game has one; the workspace's own stay as they are, and what isn't added is listed in the answer's `notes`. On a
  team server only an admin writes scripts.
- **Saving a file takes the area off the server,** so it is refused as an export is when an assignment it needs has ended.
- **An invitee** reaches neither route in someone else's workspace, and an admin's read-only view of another workspace refuses
  the open.
- **The activity log** records `area_file_save` and `area_file_open`, each with what it carried or brought.

## Round trips with the toolset

Every export leaves the editable area beside the area's files: in the module file as the resource `<resref>.dat`, and in a
package as `<resref>.lsarea` beside `<resref>.are.json` (an area file with `exported.json`, a summary of what the export left).
A publish sends it as the form part `area_source` (`source_<name>` in a module publish), apart from `module.zip`, so a review
service that doesn't take it yet publishes as before; one that does commits it beside the area's files, and sends it back as
`source` with the area (REVIEW-SERVICE.md, `GET /api/v1/areas/<resref>`). An import that finds it
(or whose area is one the builder exported) opens the editable area with the toolset's changes merged in instead of importing
the tiles (`docs/DESIGN-round-trip.md`); `POST /api/round-trip?name=[&undo=<n>]` undoes a clash, or puts the note away.
A canvas takes its piece too (`&piece=<id>`), and `undo=all`.

## Audit log, hidden mark, notices

- **Audit log:** one JSON line per event in `audit/<year>-<month>.jsonl`: when, who, the client address (the last
  `X-Forwarded-For` entry), what, which area, allowed or refused, and a few words. It records searches, imports, exports,
  assignments, packages and publishes, an admin viewing a workspace, invites (`invite`, `uninvite`), hand-overs (`handover`),
  joins of a live session (`join`), problem reports (`report`, with the report's number and title), refusals, and an invitee's refused requests
  (`shared`, once a minute per user, owner and route). Admins read it
  with `GET /api/audit` and the **Activity** button. A request without the proxy secret is logged with the address it
  connected from and no user: its `X-Forwarded-For` and user header are its sender's choice. Refusals are logged once a minute
  per address, for at most 1,024 addresses a minute.
- **Search limit:** builders may search `LANDSCAPER_SEARCH_PER_MIN` (30) and `LANDSCAPER_SEARCH_PER_DAY` (300) times; more is a 429
  and is logged. Admins are not limited. The count is in memory.
- **Hidden mark:** every export on a team server carries a per-builder, per-area id (12 hex digits, kept in `markers.json`) in the
  area's variables and comments and on its objects, so a leaked area can be traced to a workspace: `landscaper marker <id>` on
  the server (in a container, `docker compose exec landscaper landscaper marker 3f9a0c12b7de`) says which builder and area it
  belongs to. The id is the `ls_ref` variable, or `ref:<id>` in the area's comments. It deters; someone who knows can strip it.
  Publishing and packaging take it out.
- **Notices:** with `LANDSCAPER_DISCORD_WEBHOOK` set, a message is posted when a builder imports an existing area, tries one that
  isn't theirs, or hits the search limit: at most one of each kind per person every ten minutes, the rest only in the activity
  log. A failed post never fails the request, and its log line never holds the webhook's address (that is its token).

## Reports

With `LANDSCAPER_REPORTS_URL` and `LANDSCAPER_REPORTS_KEY` set, the editor's **Help > Report a problem…** and **Report this**
send a report to the team's reports hub instead of opening the public report page; without them they say to report to the team.

- `POST /api/report` takes `{ title, text, context: { editor, platform, browser, area_name, errors } }` from a signed-in user
  (an invitee too: the editor sends it without `in=`, as their own) and answers `{ id, url }`, or an error the editor shows: 503
  without the two settings, 400 for a report without a title, 502 when the hub is down or refuses (its own words for a 4xx), and
  429 when the hub says the reporter sent too many. It is allowed in an admin's read-only view of a workspace: it changes none.
- The engine sends `POST $LANDSCAPER_REPORTS_URL/api/v1/reports` with `Authorization: Bearer $LANDSCAPER_REPORTS_KEY`, as
  `{ type: "bug", area: "landscaper", title, text, source: "forge", reporter_account, private_context, audience: "team" }`,
  and waits 15 s at most.
  `audience: "team"`: a team server's reporters are its builders, so the hub discusses the report among the team.
  The address is the setting's alone: nothing the page sends goes into it. The page never sees the key.
- Every field is capped (title 200 characters, text 8,000, each context field 120, 10 errors of 300, the body 64 KB) and has its
  control characters taken out. The engine's version in the context is its own, not the page's; the context also names the user
  (`user`) and the browser's `User-Agent` (`user_agent`, 300 characters). The hub keeps the context for the team.
- `reporter_account`: with `LANDSCAPER_ACCOUNT_HEADER` set (for Authentik, `X-authentik-uid`, the same id as the `sub` its sign-in
  gives a website), the value of that header, so the report is the user's own on the hub's site. Set it only when the proxy always
  sets that header itself: a forward-auth proxy passes on the headers it doesn't set, so a builder could otherwise send another
  person's id. Unset, a report has no account and the team knows the reporter by `user`.
- `LANDSCAPER_REPORTS_PAGE` (optional): the page of a report, `{id}` for its number (for example
  `https://www.example.org/feedback/{id}`); the editor links it after sending.
- Each report is an audit log line (`report`).

## Modules, blueprints and scripts

- **With a review service** (`LANDSCAPER_REVIEW_URL`, `LANDSCAPER_REVIEW_KEY`): the area list, the areas themselves (fetched only
  after the assignment check and converted in a temporary folder that is removed straight after), blueprints, conversations and
  scripts come from that service, so the team server holds no copy of the module and no repository token. Every call is in
  [REVIEW-SERVICE.md](REVIEW-SERVICE.md).
- **Without one:** they are read from a checkout (`LANDSCAPER_MODULE_REPO`, laid out as `LANDSCAPER_LAYOUT` says).

## Exports and testing

A test module is a skeleton: the area, a start point and the hak list, with no scripts or blueprints of the module. Export builds it
into the person's `nwn/modules` and `nwn/hak`. If the review service runs a dev server, **Try on dev** in the Publish dialog
puts the export there with no restart, one trial per builder; new scripts can't be tried there and go through Publish.

## Publishing

- **A package** (no review service needed): files in the layout of the module's source, to commit yourself.
- **Pull requests** (with a review service): the same files, checked and opened for review. Nothing is merged by the Landscaper.
- Either way it is what the **last export** built, and a pre-publish check must pass first (see BUILDER-WORKFLOW.md).

## Saved versions

With `LANDSCAPER_GITEA_URL`, `LANDSCAPER_GITEA_TOKEN` and `LANDSCAPER_GITEA_REPO` set, **Save version** commits the editor's copy of
an area (and where an import came from) to a branch `build/<user>/<area>` of that Gitea repository, authored by the builder. The
repository should be readable by admins only: an area built from an existing one carries its ground. Autosave never commits.

## Requests and concurrency

Each request is answered on its own thread and a person's identity belongs to that thread. Heavy jobs (check, export, import,
re-import) take turns, one at a time; everything else carries on. On your own machine requests are answered one at a time.

- **Saves of one area take turns**, and a save never leaves the area missing: the editor's copy is replaced in one step, and the
  one before is kept as `<name>.json.bak`.
- **A new area never replaces another without the builder agreeing.** The first save of a new area (`/api/save?name=<name>&new=1`)
  is answered 409 when the workspace already has an area of that name (a working copy, an export or an import), and so is a save
  whose area was created separately from the saved copy (its `created` differs). The answer is
  `{ "error": "there is already an area called <name>: open it, pick another name, or replace it", "exists": "<name>" }`, and
  nothing is written. The editor then asks; `&replace=1` replaces the working copy, keeping the old one as
  `<name>.json.replaced-<Unix seconds>` and its edit history as `<name>.history.replaced-<Unix seconds>` (on a team server, the
  newest 3 of each).
- **Two tabs or computers on one area don't save over each other.** Opening an area (`GET /api/area`) answers its version in
  the `X-Landscaper-Version` header (16 hex digits of the working copy's FNV-1a hash, or `none` without a working copy), and a
  save answers the new one (`{ "saved", "version" }`). The editor sends the version its area started from with each save
  (`&base=<version>`); when the working copy has changed since, the save is answered 409 with
  `{ "error", "exists": "<name>", "moved": true, "saved": <Unix seconds>, "version": "<the one there now>" }` and nothing is
  written. The editor then keeps its copy in the browser and asks which to keep; `&replace=1` saves over the other, keeping it
  as `<name>.json.replaced-<Unix seconds>`. The version comes from the file's bytes, not its time, so a tab's own autosaves in
  quick succession never refuse each other; a save without `base` (an older editor) isn't checked.
- **A delete never removes what another tab has saved since.** `DELETE /api/area` takes the area's lock as a save does, and needs
  the version the editor holds (`&base=<version>`, `none` for an area with no working copy): when the working copy has changed
  since, it is answered 409 with the same body as a save's (`"moved": true`), and nothing is deleted. A re-import takes the
  area's lock as well, so a save never lands in the middle of one.
- **An import never takes an existing area's name** either (a working copy, an export or an import): `/api/import` answers 409
  with the same body, and nothing is imported. Over a working copy alone, the editor would open the old copy, and its next
  export would take in the import's objects.
- **A client can't hold a thread.** Every read and write on a connection waits 30 s at most, and a request's line and headers
  must arrive within 30 s and 1 MB (read as they come, before anything else looks at the request: 414 for a longer request
  line, 431 for longer headers, 408 for a slow one). A request's body must keep up 16 KB/s on average after its first 20 s, or
  it is answered 408 and an upload gives back its turn. One person's requests may be sending at most 8 bodies at once (429).
  An area's body is at most 8 MB, but 32 MB on the routes that keep or show its Draw curves (a save, an export or check, a
  live session's saved copy, a look in game) and 72 MB for a canvas save; a body over 8 MB there waits for one of 3 turns
  server-wide, held while it is read and parsed, and by an export job or a look until it runs (503 after 30 s without
  one), so a team's large saves and queued jobs can't each take half a gigabyte at once.
  A body a request is refused without (413, 429, 403) is thrown away by its connection, never by an answer thread. A
  connection idle for 30 s between requests is closed. At most 512 connections are read at once and 512 more wait; past that a
  new connection is closed at once. A request whose body is framed two ways (a `Transfer-Encoding` other than `chunked` alone, or
  one with a `Content-Length`) is answered 400 and its connection closed, so nothing can be hidden in a body past the proxy
  (request smuggling). The engine's HTTP server is tiny_http_dh, the maintained fork of tiny_http, with a patch of ours for this
  (`vendor/tiny_http/LANDSCAPER.md`).
- **A failed export or re-import changes nothing.** An export replaces the module in one step (the one before is kept as
  `<module>.mod.bak`) and puts back its own files if it fails; a failed re-import keeps the earlier import.
