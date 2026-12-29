# Sourced by run_tests.sh and compare_bytecode.sh.

# The minor versions of `PythonVersion::SUPPORTED_MINORS`
SUPPORTED="3.11 3.12 3.13 3.14 3.15"

# Prints the interpreter for `3.14` (one managed by uv, or else the one on PATH), or for a
# command or a path, that itself. Fails if there is none.
find_python() {
    local ver="$1" py
    if [[ ! "$ver" =~ ^3\.[0-9]+$ ]]; then
        command -v "$ver"
        return
    fi
    for py in ~/.local/share/uv/python/cpython-"$ver"[.-]*/bin/python"$ver"; do
        if [[ -x "$py" ]]; then
            echo "$py"
            return
        fi
    done
    command -v "python$ver"
}
