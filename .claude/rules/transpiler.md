---
paths:
  - "crates/erg_compiler/transpile.rs"
  - "crates/erg_compiler/link_hir.rs"
  - "crates/erg_compiler/lib/core/_erg_import.py"
  - "tests/transpile_diff.rs"
---

# The transpiler

## Scopes

A multi-line `if` (a `match`, a lambda of several chunks, a multi-chunk definition) is
not an expression in Python, so the transpiler writes it as a function and calls it.
That function is emitted **where it is used** (`PyScriptGenerator::pending`, flushed by
`write_block` before each statement), not hoisted into the prelude at module level.
Hoisted, it could see none of the locals around it, which is why every definition
inside a block used to be written `global` — one variable per name for the whole
program, so a recursive call overwrote its caller's and closures made in a loop shared
one. A `lambda` cannot hold statements, so a one-chunk lambda that turns out to need
them becomes a function too.

## Modules

The bytecode backend links every imported Erg module into the one `.pyc`
(`HIRLinker::link`); the transpiler keeps them apart (`HIRLinker::link_separately`).
`erg transpile main.er` writes `main.py` and, if the program imports Erg modules,
`main_erg/` beside it: a file per module and `_runtime.py`.

- The runtime (`Nat`, `Error`, ...) must exist once. With a copy inlined in every file
  there would be as many classes `Nat`, and `x in Nat` would fail across modules. A
  program without imports still has it inlined and is one file.
- The files go into a directory of their own and not beside the sources: `foo.py` may be
  the user's, and `json.er` or the standard library's `abc.er` would hide Python's module.
- The directory is flat (`foo/bar.er` is `foo_bar.py`): importing `foo.bar` in Python
  runs `foo` first. `SeparateModules::name` keeps the names apart.
- `PyScript::modules` hands the files to an embedder; only `exec` writes them.

A Python module that belongs to the program (`pyimport "./foo"`) is named from the
directory of the main module, whichever module imports it (`HIRLinker::py_module_path`).
Python has that directory on `sys.path` when it runs a script; `CodeObj::exec` puts it
there for `erg main.er`. Never name one by the path it was opened with.

One outside of that directory (used by `import "../lib/m"`) is not on `sys.path`. The linker
writes `import_local__("../lib", "foo")` (`lib/core/_erg_import.py`): the directory from that of
the main module, found again at run time, and the name from there, or from where its package
begins. The function puts the directory at the end of `sys.path`, for what `foo` imports from
beside it, and loads `foo` under another name if `foo` is already the name of another module.
Never depend on the working directory.
