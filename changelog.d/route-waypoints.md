<!-- markdownlint-disable-file MD041 -->
- **report.json lists the clicks of a route too long for one click**: its entry in `checked_routes` has `waypoints`, the
  points the path check clicked in order (the goal last), so an outside run can walk the route as the check did
  ([export](../docs/handbook/export.md)).
