#!/bin/sh
# clean.sh — reclaim disk space from llg build and cache artifacts.
#
# Removes, by default, Slang CMake trees under target/slang/<triple>/<profile>/
# except the selected one ($CARGO_BUILD_TARGET, else `[build] target` from
# .cargo/config.toml, else the `rustc -vV` host; $CARGO_BUILD_PROFILE, else debug),
# and generated model trees under build/sim/ and target/sim/ (cargo collects neither).
# Cargo's profile trees, vendor/, tests/ and docs/ are never touched; every rm path is
# derived from this script's location and fixed names and must resolve inside the
# repository, so no user-supplied path reaches rm.
#
# Options:
#   --dry-run   list what would be removed (with sizes); delete nothing
#   --all       also remove the selected target/slang tree (forces a Slang rebuild)
#   --logs      also remove stale *.log files at depth <= 2 under the repo root and target/
#   --help      this text
#
# Usage: scripts/clean.sh [--dry-run] [--all] [--logs]

set -eu

repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
target=$repo/target

dry=0
all=0
logs=0
usage() {
    sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'
    exit "${1:-0}"
}
while [ $# -gt 0 ]; do
    case $1 in
        --dry-run) dry=1 ;;
        --all) all=1 ;;
        --logs) logs=1 ;;
        --help|-h) usage 0 ;;
        *) printf 'clean.sh: unknown option: %s (try --help)\n' "$1" >&2; exit 2 ;;
    esac
    shift
done

removed_bytes_before=$(du -sh "$target" 2>/dev/null | cut -f1 || true)

# Remove one path if it is a non-empty relative-to-repo fixed artifact.
remove() {
    path=$1
    label=${2:-}
    case $path in
        "$repo"/*) ;;                      # only artifacts inside the repo
        *) printf 'clean.sh: refusing path outside repo: %s\n' "$path" >&2; return 0 ;;
    esac
    [ -e "$path" ] || return 0
    size=$(du -sh "$path" 2>/dev/null | cut -f1)
    if [ "$dry" = 1 ]; then
        printf 'would remove  %8s  %s%s\n' "$size" "${path#"$repo"/}" "${label:+  ($label)}"
    else
        printf 'removing      %8s  %s%s\n' "$size" "${path#"$repo"/}" "${label:+  ($label)}"
        rm -rf -- "$path"
    fi
}

printf 'repository: %s\n' "$repo"
[ "$dry" = 1 ] && printf 'mode: DRY RUN (nothing deleted)\n'

# ---- (a) target/slang: keep only the selected triple/profile unless --all
if [ -d "$target/slang" ]; then
    cur_triple=${CARGO_BUILD_TARGET:-}
    if [ -z "$cur_triple" ]; then
        # Honor a configured default target so its tree is never deleted as
        # "unselected": first uncommented target = "…" under [build].
        for cfg in "$repo/.cargo/config.toml" "$repo/.cargo/config"; do
            [ -f "$cfg" ] || continue
            cur_triple=$(sed -n '/^\[build\][[:space:]]*$/,/^\[/s/^[[:space:]]*target[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$cfg" 2>/dev/null | head -n 1)
            if [ -n "$cur_triple" ]; then break; fi
        done
    fi
    if [ -z "$cur_triple" ]; then
        cur_triple=$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')
    fi
    cur_profile=${CARGO_BUILD_PROFILE:-debug}
    if [ "$all" != 1 ] && [ -z "$cur_triple" ]; then
        printf 'clean.sh: cannot determine the host triple (no rustc?)\n' >&2
        printf 'clean.sh: set CARGO_BUILD_TARGET or pass --all to remove everything\n' >&2
        exit 1
    fi
    for tdir in "$target/slang"/*/; do
        [ -d "$tdir" ] || continue
        triple=${tdir#"$target/slang/"}
        triple=${triple%/}
        for pdir in "$tdir"*/; do
            [ -d "$pdir" ] || continue
            profile=${pdir%"${pdir##*[!/]}"}   # strip trailing slash(es)
            profile=${profile##*/}
            rel=$triple/$profile
            if [ "$all" = 1 ]; then
                remove "${pdir%/}" "slang build $rel (forced by --all)"
            elif [ "$rel" = "$cur_triple/$cur_profile" ]; then
                printf 'keeping       %8s  slang/%s (selected)\n' \
                    "$(du -sh "$pdir" 2>/dev/null | cut -f1)" "$rel"
            else
                remove "${pdir%/}" "slang build $rel (selected: $cur_triple/$cur_profile)"
            fi
        done
    done
fi

# ---- (b) build/sim and legacy target/sim: generated model sources + CMake
#      trees (the sim dirs themselves stay)
for sim in "$repo/build/sim" "$target/sim"; do
    [ -d "$sim" ] || continue
    for dir in "$sim"/*/; do
        [ -d "$dir" ] || continue
        remove "${dir%/}" "simulator model output"
    done
done

# ---- (c) optional: stale logs near the root
if [ "$logs" = 1 ]; then
    find "$repo" -maxdepth 2 -name '*.log' -type f 2>/dev/null | while IFS= read -r f; do
        remove "$f" "stale log"
    done
fi

if [ "$dry" != 1 ]; then
    printf 'done. target size: %s -> %s\n' \
        "${removed_bytes_before:-?}" "$(du -sh "$target" 2>/dev/null | cut -f1 || echo '?')"
fi
