# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Erg is a statically typed programming language that compiles to Python bytecode, with Rust-like
robustness and Python interoperability. The compiler is written in Rust.

## Commands

```bash
# Build
cargo build                        # Debug build

# Test
cargo test --features large_thread # All tests (use large_thread to prevent stack overflow)
cargo test --package erg_parser    # Test specific crate
cargo test -- --nocapture          # With output

# Lint
cargo clippy --all --all-targets -- -D warnings
cargo fmt --all -- --check

# Run
cargo run -- examples/hello_world.er          # Execute Erg file
cargo run -- --mode check examples/file.er    # Type check only
cargo run --features debug -- file.er         # Debug mode

# Install locally
cargo install --path . --features els
```

`.cargo/config.toml` has shortcuts: `cargo rd` (run with debug), `cargo b_full_re` (full release
build), `cargo lex/prs/chk/cmp file.er` (run up to one compiler stage).

## CI requirements

- Tests pass on Windows, Ubuntu, macOS with Python 3.11-3.15
- No clippy warnings (`-D warnings`)
- ELS tests use nextest with retries due to timing sensitivity

## Architecture

Compilation pipeline:

1. **Lexing** (erg_parser/lex.rs): Source → TokenStream
2. **Parsing** (erg_parser/parse.rs): TokenStream → AST
3. **Desugaring** (erg_parser/desugar.rs): Expand nested vars, desugar patterns
4. **AST Linking** (erg_compiler/link_ast.rs): Link class methods to definitions
5. **Lowering** (erg_compiler/lower.rs): AST → HIR (name resolution + type inference)
6. **Effect Check** (erg_compiler/effectcheck.rs): Verify side-effect safety
7. **Ownership Check** (erg_compiler/ownercheck.rs): Verify ownership rules
8. **Optimization** (erg_compiler/optimize.rs): Dead code elimination
9. **Code Generation** (erg_compiler/codegen.rs): HIR → Python bytecode

There are two backends, bytecode (codegen.rs) and the transpiler to Python (transpile.rs), and
their outputs must match (`tests/transpile_diff.rs`). A change to one usually needs the other.

`els` is the language server, and `erg_pydecl` converts Python stubs (.pyi) to Erg declarations.

Feature flags that are not obvious from their names: `full` = els + full-repl + unicode + pretty;
`large_thread` = larger stack for tests; `pydecl` = parser-based .pyi conversion.

## Python runtime

Python 3.11-3.15 required: the versions CPython still maintains. The range is
`PythonVersion::SUPPORTED_MINORS` (erg_common/python_util.rs); anything outside it is refused with
an error, never guessed at. `pyfinder::find_python` takes the interpreter the project chose (config,
venv, conda, poetry, pyenv) or fails if that one is unsupported, and otherwise the first supported
one installed. The build script (build.rs) detects the Python version at compile time.
Use `--py-command <path>` to target a specific interpreter (e.g. `--py-command python3.13`).

## Pitfalls

The details are in `.claude/rules/`. A rule is loaded when a file it covers is opened with
Read/Edit; if you only use shell commands, read the rule yourself before changing the area.

| Area | Must not be broken | Rule |
| ---- | ------------------ | ---- |
| Builtin classes, parser recursion | One builder or method per group: large functions overflow a 2 MiB stack. Do not reorder registrations | `stack-size.md` |
| Opcodes | An instruction is an `Op` (a name) until `emit_op`/`emit_jump` writes it: never type in its number, its cache or a jump distance. Branch on `Features`, not on the version | `bytecode.md` |
| Closures, operators, glue patches | Codegen, its capture pre-scan and the transpiler must apply the same predicates | `codegen-hir.md` |
| Modules | Never derive a module's name from the text of an `import` | `modules.md` |
| Transpiler, local Python modules | Never depend on the working directory | `transpiler.md` |
| Standard library | Per-user files go to `erg_user_path()`, never to `erg_path()` | `stdlib-path.md` |
| `.pyi` stubs | `mod_name()` must strip `.pyi` like `.py`/`.d.er` | `pyi.md` |
| ELS | A `Position`/`Range` is always UTF-16; convert at the boundary only. Lock `shared.graph` once per function | `els.md` |
| Native compiler | Not on every branch: check that `crates/erg_native/` exists | `native.md` |
