# Transpiler coverage survey

`erg --mode transpile file.er` writes a Python script that must behave like the
bytecode backend. `tests/transpile_survey.py` runs every program under
`tests/should_ok/` and `examples/` through both backends and classifies the
result; `tests/transpile_diff.rs` is the regression test for the cases that
already agree (add a case there for every group fixed).

```bash
cargo build
python3 tests/transpile_survey.py . /tmp/transpile_survey   # summary.tsv + details/
```

The survey runs with one interpreter (the third argument, or the one that runs the
script); the figures below are from Python 3.13. Addresses (`0x...`) are left out of the
comparison, as no two runs agree on them.

## Totals

| Class | 2026-09-05 (start) | after the class rewrite | 2026-12-29 | Meaning |
| ----- | ---: | ---: | ---: | ------- |
| OK | 57 | 69 | 149 | both backends print the same thing |
| TRANSPILE_FAIL | 40 | 25 | 0 | the transpiler fails or panics |
| PY_ERROR | 40 | 40 | 1 | the generated Python fails to parse or raises |
| MISMATCH | 0 | 3 | 8 | the outputs differ; not a defect in any of the eight (see below) |
| BC_FAIL | 19 | 19 | 17 | the bytecode backend itself fails; out of scope (see below) |
| Files | 156 | 156 | 175 | |

Of the 158 programs the bytecode backend runs, 149 (94 %) print the same thing
transpiled, and 8 more differ only in what the two cannot agree on.

## Done

- **Classes** (`write_classdef`): `Class()`, `Class {record}`, `Class Int`
  (the value kept as `base__`), `Inherit X` (`class Y(X)`, with
  `super().__init__(*args, **kwargs)` when the constructor takes nothing), a
  user `__init__!` body after the field assignments, `__del__!` as `__del__`,
  `new` with as many parameters as the constructor, `__class_getitem__` for a
  polymorphic class, `Self` as the class's name.
- **Names**: a private (or restricted, `::[<: Self]x`) attribute or method is
  one name for the whole class, `x__`, at its definition, in the record
  literal that fills it and at `self::x`; a parameter keeps its source name
  (as the bytecode backend does, with a `_` after a Python keyword) so a
  keyword argument and a `**kwargs` key match it; `*args` / `**kwargs`
  parameters are written; a raw identifier (`'test_one'`) is spelled exactly
  when Python can, so `unittest` finds the test.
- **Decorators** are written (`@staticmethod`); `Override` and `Inheritable`
  are compile-time and dropped.
- An attribute definition's target is written without the builtin class
  wrapper (`Nat((C).i) = ...` was a `SyntaxError`).

- Since the class rewrite: `match` arms on types and patterns, imported modules (a file
  each, in `<main>_erg/`), `Trait` / `Structural` at run time, the `?` operator, `*args`
  spreading, the scopes of blocks, keyword arguments of builtins, and a zero `Ratio`
  literal with a huge exponent.

## What is left

**PY_ERROR (1)**: `examples/use_py`. A `pyimport` of a module beside the program is written
relative to the directory the compiler ran in (`__import__("examples.declare")`), which
the bytecode backend has on `sys.path` and `python examples/use_py.py` has not. It works
if the program is transpiled in its own directory.

**MISMATCH (8)**, none of them a transpiler defect:

| # | Difference | Files |
| - | --- | --- |
| 7 | the name of a class in a default `repr` (`<module>.C` and `__main__.C_L6`; `_erg_str.Str` and `__main__.Str`) | class, init_del, record (examples); context_manager, foreign_keyword, inherit, self_type |
| 1 | prints the current time and hashes, which change with every run | pyimport |

## BC_FAIL (17)

| # | Cause | Files |
| - | --- | --- |
| 9 | meant to fail: demonstrates an error, panics, or exits with a code | assert_cast, list, move_check, pyimport, refinement, set, side_effect (examples); try_op_panic, unwrap_panic |
| 3 | declarations only, or uses one that has no implementation | declare.d (examples); ndarray.d, dependent_refinement |
| 1 | needs packages that are not installed | external (examples) |
| 2 | **limitation of the compiler**, the same in both backends | glue_patch, impl |
| 2 | **outdated program** that no test runs | none, untyped_pyimport |

- `glue_patch`: in `f|T <: Reverse| y: T = y.rev()` the method comes from a patch of `Str`,
  but the body is compiled once for every `T` and calls `y.rev()` on the `Str` itself. A
  direct `"hello".rev()` works. `tests/test.rs` only compiles the file for this reason.
- `impl`: `.C` implements both `Add(Nat)` and `Add(Int)`. The type checker picks one by the
  argument, but both are written as `__add__`, so the second overwrites the first and
  `c + 1` gives a `.C` where a `Nat` is expected. `tests/test.rs` expects the run-time error.
- `none`: `!None` is refused, as its comments ask, since `NoneType` is not `Mutizable`. It
  belongs in `tests/should_err/`.
- `untyped_pyimport`: it assumes that `wave` has no declaration, but `lib/pystd/wave.d.er`
  exists now, and declares no `open`.
