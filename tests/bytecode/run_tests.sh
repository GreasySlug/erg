#!/usr/bin/env bash
# Compiles each .er of this directory for a Python version, and runs the .pyc with it.
#
# Usage:
#   ./tests/bytecode/run_tests.sh [version or python command]...
#
# Examples:
#   ./tests/bytecode/run_tests.sh                 # every supported version installed
#   ./tests/bytecode/run_tests.sh 3.14            # one version
#   ./tests/bytecode/run_tests.sh /path/to/python
#
# `ERG` is the compiler to test; without it, a debug build is made.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
source "$SCRIPT_DIR/find_python.sh"

pythons=()
if [[ $# -ge 1 ]]; then
    for arg in "$@"; do
        if ! py="$(find_python "$arg")"; then
            echo "ERROR: $arg not found" >&2
            exit 1
        fi
        pythons+=("$py")
    done
else
    for ver in $SUPPORTED; do
        if py="$(find_python "$ver")"; then
            pythons+=("$py")
        else
            echo "Python $ver: not installed, skipped"
        fi
    done
    if [[ ${#pythons[@]} -eq 0 ]]; then
        echo "ERROR: no supported Python found" >&2
        exit 1
    fi
fi

if [[ -z "${ERG:-}" ]]; then
    echo "Building erg..."
    cargo build --manifest-path "$PROJECT_DIR/Cargo.toml" 2>&1 | tail -1
    ERG="${CARGO_TARGET_DIR:-$PROJECT_DIR/target}/debug/erg"
fi

# The .pyc is written beside the source, so the sources are copied: runs for several
# versions do not overwrite each other's, and nothing is left in the tree.
WORK_DIR=$(mktemp -d)
trap 'rm -rf "$WORK_DIR"' EXIT

passed=0
failed=0
errors=""

for PY in "${pythons[@]}"; do
    version="$("$PY" -c 'import sys; print("%d.%d.%d" % sys.version_info[:3])')"
    echo ""
    echo "Python $version ($PY)"
    dir="$WORK_DIR/$version"
    mkdir -p "$dir"
    cp "$SCRIPT_DIR"/*.er "$dir"

    for er_file in "$dir"/*.er; do
        name="$(basename "$er_file" .er)"
        printf "  %-25s" "$name"

        if ! out=$("$ERG" --py-command "$PY" --mode compile "$er_file" 2>&1); then
            echo "COMPILE_FAIL"
            errors+=$'\n'"  $version $name: compile error"$'\n'"$out"$'\n'
            failed=$((failed + 1))
        elif ! out=$("$PY" "${er_file%.er}.pyc" 2>&1); then
            echo "RUNTIME_FAIL"
            errors+=$'\n'"  $version $name: runtime error"$'\n'"$out"$'\n'
            failed=$((failed + 1))
        else
            echo "OK"
            passed=$((passed + 1))
        fi
    done
done

echo ""
echo "Results: $passed passed, $failed failed (${#pythons[@]} versions)"

if [[ -n "$errors" ]]; then
    echo ""
    echo "Failures:"
    printf '%s\n' "$errors"
    exit 1
fi
