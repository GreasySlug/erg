---
paths:
  - "crates/erg_pydecl/**"
  - "src/pydecl.rs"
  - "crates/erg_compiler/build_package.rs"
  - "crates/erg_common/io.rs"
  - "crates/erg_common/pathutil.rs"
---

# Python type stub (.pyi) handling

When importing a Python module, `.d.er` declarations take priority; if absent, a `.pyi`
stub is resolved (`Input::resolve_pyi`, PEP 561 `-stubs` packages supported, gated by
`respect_pyi`, default on) and converted in-memory to Erg declaration syntax in
`build_package.rs::parse()`, then checked in "declare" mode (all symbols public).

- With feature `pydecl`: full conversion via `erg_pydecl` (rustpython-parser based;
  classes, generics via TypeVar quantifiers, overloads, Literal, Callable, etc.).
  Each generated chunk is validated with `SimpleParser`; invalid chunks are dropped.
- Without the feature (or on conversion failure): falls back to line-based
  `preprocess_pyi` (functions and variable annotations only, classes skipped).
- For untyped `.py`-only modules, `--use-pylyzer` invokes the external pylyzer
  (`pylyzer --dump-decl`) to generate `.d.er` files (unchanged behavior).
- Pitfall: `mod_name()` in erg_common/pathutil.rs must strip `.pyi` like `.py`/`.d.er`,
  otherwise class qual_names become `mod.pyi::Class` and instance types fail to resolve.
