- On a team server, an area's owner, or an admin for anyone's, can hand the area over to another builder
  (`POST /api/areas/handover?area=&to=[&owner=][&dry=1]`): it moves to their workspace with its export, hak, module, import
  and the assignment its rework needs, so they export and publish it as their own. The old owner keeps a copy in `deleted/`.
