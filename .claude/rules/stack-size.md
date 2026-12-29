---
paths:
  - "crates/erg_compiler/context/initialize/**"
  - "crates/erg_parser/parse.rs"
  - "crates/erg_parser/desugar.rs"
  - "crates/erg_parser/tests/parse_test.rs"
  - "tests/embed.rs"
---

# Builtin classes, the parser and stack size

`Context::init_builtin_classes` (erg_compiler/context/initialize/classes.rs) builds the
~200 builtin classes in groups, one builder function each, and registers them in one
place afterwards (`register_builtin_classes`). Keep it that way: a debug build gives
every temporary of a function its own stack slot, and as one function its frame was
1.9 MiB, which overflowed the 2 MiB thread `tests/embed.rs` (and any program embedding
the compiler) runs on. When adding a class, build it in the builder of its group, add
its context to that group's struct, and register it in `register_builtin_classes`.
Registration order is observable (`register_methods` keeps method candidates in
registration order), so do not move a registration. The type variables (`QVars`) are
made once and handed down; a named variable carries a fresh id, so do not remake them.
`cargo test -p erg --test embed` runs on a plain 2 MiB thread and is the regression check.

The same goes for the functions of the parser that recurse for each level of nesting
(`Parser::try_reduce_expr_prec`, `try_reduce_bin_lhs`, `Desugarer::perform_desugar`): each kind of
expression is handled in a method of its own. In one function they took 100 KiB per level, and
`1 + 1 + ...` with 17 terms overflowed a 2 MiB thread. `deep_nesting` in
`crates/erg_parser/tests/parse_test.rs` is the check.
