#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Runs the tests that need the game's files: every test marked `#[ignore = "needs the game's files ..."]`, and no other ignored
# one. CI has no game (the repository is public, so no runner of ours may hold it), so run this where there is an install,
# before a change to the export, the import or what they read from the game, and now and then besides: nothing else notices
# when one of these tests stops passing.
#
# Usage: NWN_ROOT=<the game> scripts/game-tests.sh [cargo test options, e.g. --release]
# Exit status: 0 when every test passes, 1 otherwise, 2 without NWN_ROOT.

set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

if [ -z "${NWN_ROOT:-}" ] || [ ! -d "$NWN_ROOT" ]; then
    echo "set NWN_ROOT to the game's folder (the one holding data/ and lang/)" >&2
    exit 2
fi
command -v nwn_gff > /dev/null || echo "WARNING: nwn_gff is not on the PATH: tests/package_layouts.rs will fail" >&2

# Each marked test's target (`--test <file>` for tests/, `--lib` for src/) and name: the `fn` after its mark.
declare -A tests=()
# shellcheck disable=SC2016 # awk's own $0
marked='/#\[ignore = "needs the game.s files/ { marked = 1; next }
    marked && match($0, /fn [a-z0-9_]+/) { print FILENAME, substr($0, RSTART + 3, RLENGTH - 3); marked = 0 }'
while IFS=' ' read -r file name; do
    case "$file" in
        tests/*) target="--test $(basename "$file" .rs)" ;;
        *) target="--lib" ;;
    esac
    tests[$target]+=" $name"
done < <(find tests src -name '*.rs' -print0 | xargs -0 awk "$marked")

if [ "${#tests[@]}" -eq 0 ]; then
    echo "no test is marked as needing the game's files" >&2
    exit 1
fi

failed=()
mapfile -t targets < <(printf '%s\n' "${!tests[@]}" | sort)
for target in "${targets[@]}"; do
    printf '\n== %s:%s\n' "$target" "${tests[$target]}"
    # shellcheck disable=SC2086 # the target's words and the test names are separate arguments
    cargo test --locked $target "$@" -- --ignored ${tests[$target]} || failed+=("$target")
done

echo
if [ "${#failed[@]}" -gt 0 ]; then
    echo "FAILED: ${failed[*]}"
    exit 1
fi
echo "Every test that needs the game's files passed."
