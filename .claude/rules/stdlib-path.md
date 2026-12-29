---
paths:
  - "crates/erg_common/env.rs"
  - "build.rs"
  - "crates/erg_compiler/build.rs"
  - "src/main.rs"
  - "src/lib.rs"
  - "install.sh"
  - "install.ps1"
  - "tests/embedded_lib.rs"
---

# Where the standard library comes from

`erg_common::env::erg_path()` answers with the root that holds `lib/`, trying, in order:

1. `ERG_PATH` — taken as given; a value that does not resolve is reported, not ignored.
2. Beside the executable, or one level up (`<prefix>/bin/erg` with `<prefix>/lib`) —
   how a release archive unpacks.
3. The copy built into the executable, unpacked into `~/.erg/dist/<id>`.
4. `CARGO_ERG_PATH` / `~/.erg` — what `erg_compiler/build.rs` writes on every build.

A candidate counts only if it holds `lib/core/_erg_std_prelude.d.er` (`holds_erg_lib`);
a directory merely *named* `lib/core` used to hijack the lookup.

(3) is what makes a downloaded binary work on its own: `cargo binstall`, a package
manager, and anyone moving one file onto `PATH` all leave `lib/` behind. The root
`build.rs` walks `crates/erg_compiler/lib` and generates `erg::embedded_lib` (a table of
`include_bytes!`, skipping the gitignored venv/caches); `src/main.rs` registers it with
`set_embedded_lib` before anything compiles, so **only the `erg` binary has it** — tests,
`cm` and embedders resolve as they always did. `<id>` is a hash of the content, not the
version, so editing `lib/` during development unpacks a new directory instead of being
shadowed by the previous one. Regression test: `tests/embedded_lib.rs`.

Per-user files (REPL history, the ELS log, installed packages under `lib/pkgs`) go to
`erg_user_path()` (`~/.erg`), never to `erg_path()`, which may be a read-only prefix.

`install.sh` / `install.ps1` install into `~/.erg` (`bin/erg` + `lib/`), copying over an
existing `lib` rather than replacing it so that `lib/pkgs` survives. `main.yml`'s lint job
checks both parse.
