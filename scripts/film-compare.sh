#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Exports an area twice, before and after a change, and takes stills of both in the game client at the same spots, side by
# side with what changed (docs/DEBUGGING.md, "Before and after in the game"). For changes only the game shows: the editor's
# view doesn't draw every export path (steep faces drawn from the smoothed paint, for one).
#
# Usage: scripts/film-compare.sh [options] AREA.json OUT --spot AREA@X,Y[/FACING] [--spot ...]
#   --before-ref REF    build this commit (a worktree under target/film-compare) for "before" (default: the working tree's build)
#   --before-bin PATH   a landscaper to export "before" with instead
#   --before-env V=X    an environment variable for the "before" export, such as LS_FULL_GROUND=1 (repeatable)
#   --after-bin PATH    a landscaper to export "after" with (default: this working tree, built with cargo build --release)
#   --after-env V=X     an environment variable for the "after" export (repeatable)
#   --stills N          stills a spot, one every 360/N degrees (default 4); each camera stepped back along its view line
#                       until nothing within 1.5 m blocks it, the ground or the area's trees and objects (scripts/film-spots.py)
#                       After filming, each still's camera log is checked against where film-spots.py put the camera: the
#                       script fails when one is 0.3 m or more off, and says for each still whether its camera was clear.
#   --spot S            a spot, as nwn-director's --spot (repeatable; AREA is the area's resref, `nwn-director areas MOD.mod`)
# Environment: NWN_ROOT, the game install (required: its models and textures); JOBS, export threads (default 4).
# Needs nwn-director (plenarius/nwn-director, with its camera log and spot pivots: #35, #36) on PATH: it runs the game client
# off screen, one at a time per machine; and
# nwn-bake (plenarius/nwn-bake) for the objects' sizes the cameras keep clear of (without it every object is a large tree's).
# OUT gets before/ and after/ (each export's modules/, hak/, report.json and stills/) and compare/ (side by sides and
# report.json, most changed first), files.txt: the export's files that differ, spots.txt: where each still was taken, and
# cameras.txt in before/ and after/: each still's real camera against the model, and whether it was clear.
set -euo pipefail
usage() {
    sed -n '/^# Usage/,/^set /p' "$0" | sed '$d' >&2
    exit 2
}
before_ref='' before_bin='' after_bin='' stills=4
before_env=() after_env=() spots=() args=()
while (($#)); do
    case $1 in
        --before-ref) before_ref=$2 && shift 2 ;;
        --before-bin) before_bin=$(realpath "$2") && shift 2 ;;
        --before-env) before_env+=("$2") && shift 2 ;;
        --after-bin) after_bin=$(realpath "$2") && shift 2 ;;
        --after-env) after_env+=("$2") && shift 2 ;;
        --stills) stills=$2 && shift 2 ;;
        --spot) spots+=("$2") && shift 2 ;;
        -h | --help) usage ;;
        -*) echo "film-compare: unknown option $1" >&2 && usage ;;
        *) args+=("$1") && shift ;;
    esac
done
((${#args[@]} == 2 && ${#spots[@]} > 0)) || usage
: "${NWN_ROOT:?set NWN_ROOT to the game install}"
area=$(realpath "${args[0]}")
out=$(realpath -m "${args[1]}")
cd "$(dirname "$0")/.."
command -v nwn-director > /dev/null || { echo "film-compare: nwn-director isn't on PATH" >&2 && exit 1; }

if [[ -z $after_bin ]]; then
    cargo build --release --quiet
    after_bin=$PWD/target/release/landscaper
fi
if [[ -n $before_ref ]]; then
    wt=target/film-compare/before
    git worktree remove --force "$wt" 2> /dev/null || true
    git worktree add --quiet --detach "$wt" "$before_ref"
    (cd "$wt" && CARGO_TARGET_DIR=$PWD/../target cargo build --release --quiet)
    before_bin=$PWD/target/film-compare/target/release/landscaper
    git worktree remove --force "$wt"
fi
before_bin=${before_bin:-$after_bin}

rm -rf "$out" && mkdir -p "$out"
for side in before after; do
    bin=before_bin envs=("${before_env[@]}")
    [[ $side == after ]] && bin=after_bin envs=("${after_env[@]}")
    d=$out/$side
    mkdir -p "$d/hak" "$d/xdg"
    echo "film-compare: exporting $side (${!bin}${envs[*]:+, ${envs[*]}})"
    env "${envs[@]}" XDG_DATA_HOME="$d/xdg" "${!bin}" export --jobs "${JOBS:-4}" --root "$NWN_ROOT" --user "$d" "$area" > "$d/export.log" 2>&1 ||
        { tail -n 20 "$d/export.log" >&2 && exit 1; }
    cp "$(find "$d/xdg" -name report.json | head -n 1)" "$d/report.json"
done
mod=$(basename "$(find "$out/after/modules" -name "*.mod" | head -n 1)")
(cd "$out/before" && find modules hak -type f | sort | xargs sha256sum) > "$out/before.sums"
(cd "$out/after" && find modules hak -type f | sort | xargs sha256sum) > "$out/after.sums"
diff "$out/before.sums" "$out/after.sums" | sed -n 's/^> [0-9a-f]* *//p' > "$out/files.txt" || true
echo "film-compare: $(wc -l < "$out/files.txt") of $(wc -l < "$out/after.sums") files differ (files.txt)"
for side in before after; do
    python3 - "$out/$side/report.json" "$side" << 'EOF'
import json, sys
r = json.load(open(sys.argv[1]))
print(f"film-compare: {sys.argv[2]}: routes {r['routes']['ok']}/{r['routes']['total']}, {len(r['warnings'])} warning(s)")
EOF
done
# Each still a spot of its own, placed clear of hills and trees (a still from inside one shows nothing), by the objects' sizes
# from nwn-bake when it is on PATH.
sizes=()
if command -v nwn-bake > /dev/null &&
    nwn-bake placeables --root "$NWN_ROOT" --user "$out/after" --module "$out/after/modules/$mod" "$out/placeables.json" > /dev/null 2>&1; then
    sizes=(--sizes "$out/placeables.json")
fi
mapfile -t placed < <(python3 scripts/film-spots.py "${sizes[@]}" --hak-dir "$out/after/hak" "$area" "$stills" "${spots[@]}")
shots=()
for s in "${placed[@]}"; do shots+=(--spot "$s"); done
printf '%s\n' "${placed[@]}" > "$out/spots.txt"
for side in before after; do
    echo "film-compare: filming $side"
    nwn-director film "$out/$side/modules/$mod" --local --stills 1 "${shots[@]}" --hak-dir "$out/$side/hak" \
        --out "$out/$side/stills" --time-limit 1200 > "$out/$side/film.log" 2>&1 || { tail -n 20 "$out/$side/film.log" >&2 && exit 1; }
done
nwn-director compare "$out/before/stills" "$out/after/stills" --out "$out/compare"
# Each still's real camera (nwn-director's camera log) against the model, so that the model can't drift from the client unseen.
off=0
for side in before after; do
    echo "film-compare: $side's cameras"
    python3 scripts/film-spots.py --check "${sizes[@]}" --hak-dir "$out/$side/hak" "$area" "$out/spots.txt" "$out/$side/stills" |
        tee "$out/$side/cameras.txt" || off=1
done
((off == 0)) || { echo "film-compare: a still's camera is off the model (cameras.txt): fix scripts/film-spots.py" >&2 && exit 1; }
