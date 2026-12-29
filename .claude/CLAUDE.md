# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

Erg is a statically typed programming language that compiles to Python bytecode. It features Rust-like robustness with Python interoperability. The compiler is written in Rust.

## Essential Commands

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

### Cargo Aliases (from .cargo/config.toml)

Common shortcuts: `cargo rd` (run with debug), `cargo b_full_re` (full release build), `cargo lex/prs/chk/cmp file.er` (run specific compiler stages).

## Architecture

### Workspace Crates

- **erg_common**: Shared utilities (config, logging, threading)
- **erg_parser**: Lexer and parser (TokenStream → AST)
- **erg_compiler**: Type checker and code generator (AST → HIR → Python bytecode)
- **erg_linter**: Code linting
- **els**: Language Server Protocol implementation
- **erg_proc_macros**: Internal procedural macros
- **erg_pydecl**: Converts Python type stubs (.pyi) to Erg declarations (feature `pydecl`)

### Compilation Pipeline

1. **Lexing** (erg_parser/lex.rs): Source → TokenStream
2. **Parsing** (erg_parser/parse.rs): TokenStream → AST
3. **Desugaring** (erg_parser/desugar.rs): Expand nested vars, desugar patterns
4. **AST Linking** (erg_compiler/link_ast.rs): Link class methods to definitions
5. **Lowering** (erg_compiler/lower.rs): AST → HIR (name resolution + type inference)
6. **Effect Check** (erg_compiler/effectcheck.rs): Verify side-effect safety
7. **Ownership Check** (erg_compiler/ownercheck.rs): Verify ownership rules
8. **Optimization** (erg_compiler/optimize.rs): Dead code elimination
9. **Code Generation** (erg_compiler/codegen.rs): HIR → Python bytecode

### Key Types

- `TokenStream`: Iterator of lexer tokens
- `AST`: Abstract Syntax Tree (Vec<Expr>)
- `HIR`: High-level Intermediate Representation with type information
- `CodeObj`: Python bytecode output

### Builtin classes and stack size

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

## Where the standard library comes from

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

## Feature Flags

- `parallel` (default): Compiler parallelization
- `els`: Language Server support
- `debug`: Debug logging
- `full`: All user-facing features (els + full-repl + unicode + pretty)
- `large_thread`: Larger stack for tests
- `japanese/simplified_chinese/traditional_chinese`: Localized error messages
- `pydecl`: Parser-based .pyi → Erg declaration conversion (rustpython-parser)

## Python Type Stub (.pyi) Handling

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

## CI Requirements

- Tests pass on Windows, Ubuntu, macOS with Python 3.11-3.15
- No clippy warnings (`-D warnings`)
- ELS tests use nextest with retries due to timing sensitivity

## Runtime Requirement

Python 3.11-3.15 required: the versions CPython still maintains. The range is
`PythonVersion::SUPPORTED_MINORS` (erg_common/python_util.rs); anything outside it is refused with
an error, never guessed at. `pyfinder::find_python` takes the interpreter the project chose (config,
venv, conda, poetry, pyenv) or fails if that one is unsupported, and otherwise the first supported
one installed: `python3` on `PATH`, `python3.15`...`python3.11`, `uv python find`.
The build script (build.rs) detects Python version at compile time.
Use `--py-command <path>` to target a specific interpreter (e.g. `--py-command python3.13`).

## Python Bytecode Versioning

The codegen targets multiple Python bytecode versions (3.11–3.15). Version-specific logic is split across:

### Key Files

| File | Role |
| ---- | ---- |
| `crates/erg_common/opcodeNNN.rs` | Opcode enums with raw numeric values per Python version |
| `crates/erg_common/opcode.rs` | `CommonOpcode` enum — shared opcode names with 3.11/3.12 numeric values |
| `crates/erg_common/opcode_set.rs` | `OpcodeSetVersion` — dispatch layer: method per opcode, returns correct `u8` for target version |
| `crates/erg_compiler/codegen.rs` | Main codegen — uses `CommonOpcode::*` and `self.opcode_set.*()` |
| `crates/erg_common/serialize.rs` | Magic number, .pyc header format |

### Two Opcode Write Paths (Critical for 3.13+)

Python 3.13 renumbered ALL opcodes. The codegen has two write paths:

```rust
// 1. For CommonOpcode values — translates via opcode_set before writing
self.write_opcode(LOAD_CONST);  // CommonOpcode → translate_common() → version-specific byte

// 2. For opcode_set method results — already version-specific, no translation
self.write_instr(self.opcode_set.call());  // u8, already correct for target version
```

**These cannot be merged**: 3.13 opcode values collide with CommonOpcode values (e.g. `END_FOR=11` vs `UNARY_NEGATIVE=11`).

### Adding a New Python Version

1. Create `crates/erg_common/opcodeNNN.rs` with correct opcode values (get from `python -c "import opcode; ..."`)
2. Add variant to `OpcodeSetVersion` enum and `from_python_version()` in `opcode_set.rs`
3. Add `Self::VNNN =>` arms to every method in `opcode_set.rs` (~50 methods)
4. If opcodes are renumbered (like 3.13): update `translate_common()` match table
5. Check for new/removed/changed cache entries and update `cache_entries_*()` methods
6. Check for semantic changes (stack layout, instruction format, calling convention)
7. Widen `PythonVersion::SUPPORTED_MINORS` and add the magic number range to `opt_ver_from_magic_num()`
8. Add the version to `SUPPORTED` in `tests/bytecode/find_python.sh`, and tests of what changed to
   `tests/bytecode/` (every version runs all of them)

**Common pitfalls when adding versions:**

- `edit_code()` with raw `CommonOpcode::X as usize` bypasses translation — use `translate_common()` first (3.13+)
- `codegen_v311.rs:emit_binop_instr_311()` hardcodes `Opcode311` values — must use `opcode_set.*()` methods
- New opcodes before conditional jumps (e.g., `TO_BOOL` in 3.13+) affect ALL jump offset calculations
- FOR_ITER jump target must account for new post-loop opcodes (e.g., `POP_ITER` in 3.14)

### Version-Specific Differences Summary

| Change | 3.11 | 3.12 | 3.13 | 3.14 | 3.15 |
| ------ | ---- | ---- | ---- | ---- | ---- |
| PRECALL | yes | removed | removed | removed | removed |
| LOAD_METHOD | separate opcode | merged into LOAD_ATTR | pseudo-op (=LOAD_ATTR) | pseudo-op | pseudo-op |
| LOAD_CLOSURE | separate opcode | separate opcode | pseudo-op (=LOAD_FAST) | pseudo-op | pseudo-op |
| KW_NAMES | yes | yes | removed → CALL_KW | removed | removed |
| COMPARE_OP arg | raw cmp | `(cmp<<4)\|mask` | `(cmp<<5)\|mask` | `(cmp<<5)\|mask` | `(cmp<<5)\|mask` |
| Opcode numbering | classic | classic | **completely renumbered** | renumbered (shifted from 3.13) | renumbered (shifted from 3.14) |
| PUSH_NULL order | before callable | before callable | **after callable** | after callable | after callable |
| TO_BOOL before conditional jumps | no | no | **required (3 CACHE)** | required (3 CACHE) | required (3 CACHE) |
| POP_JUMP_IF_FALSE cache | 0 | 0 | 1 | 1 | 1 |
| JUMP_BACKWARD cache | 0 | 0 | 1 | 1 | 1 |
| BINARY_OP cache | 1 | 1 | 1 | **5** | 5 |
| BINARY_SUBSCR | yes | yes | yes | **removed → BINARY_OP 26** | removed |
| MAKE_FUNCTION | flags arg | flags arg | **no arg → SET_FUNCTION_ATTRIBUTE** | no arg → SET_FUNCTION_ATTRIBUTE | no arg → SET_FUNCTION_ATTRIBUTE |
| FOR_ITER exhaustion | — | END_FOR (pops 2) | **END_FOR (pops 1) + POP_TOP** | END_FOR (pops 1) + POP_ITER | END_FOR (pops 1) + POP_ITER (**pops 2**) |
| LOAD_ASSERTION_ERROR | yes | yes | yes | **removed → LOAD_COMMON_CONSTANT** | removed |
| GET_ITER pushes | iterator | iterator | iterator | iterator | **iterator + index** |
| IMPORT_NAME arg | namei | namei | namei | namei | **`namei<<2`** |
| GET_ITER / RESUME / CALL_FUNCTION_EX cache | 0 | 0 | 0 | 0 | **1** |

### Closures (cells)

Codegen follows CPython's model; the pieces that have to agree are spread out:

- A variable a nested function reads lives in a **cell owned by the defining frame**,
  made in that frame's prologue (`MAKE_CELL`, before `COPY_FREE_VARS`/`RESUME`) —
  one cell per variable per frame. The closure tuple carries the cells; a callee
  never boxes its freevars.
- A loop body is a procedure called once per element, so its own bindings (its
  parameter, its locals) are fresh on every iteration and a closure made in the body
  keeps that iteration's value. A body whose own binding is captured is therefore
  **not inlined** (`loop_body_needs_frame`, applied identically by the capture
  pre-scan and by `emit_for_instr`/`emit_while_instr`): it goes through `for__` /
  `while__` as a real function, like a body passed as a variable always did. Splicing
  it in would leave one shared slot and Python's late binding. The transpiler applies
  the same predicate and writes `for__(xs, body)` for such a body, `for i in …:` for
  the rest.
- Which locals need cells comes from `collect_captures` (a pre-scan over the HIR using
  the `captured_names` lowering records) plus a per-function walk at emit time
  (`frame_cells`). Lambdas that codegen inlines (`if` branches, `match` arms, loop
  bodies with nothing of their own captured) are walked as part of the host frame — their `captured_names` include
  the host's own parameters, which must not become cells. Desugared lambdas
  (comprehensions) share a `Location`, so nothing is keyed by location.
- Slots are numbered as names are met, but `COPY_FREE_VARS` fills the *trailing* slots,
  so `remap_localsplus` renumbers every slot instruction at unit end to
  `CodeObj::localsplus_layout` (locals in order, captured ones marked cells in place,
  freevars last). The serializer uses the same function; they must not disagree.
- The closure tuple is built in the *callee's* freevars order.
- Variables bound in inlined control blocks (`if` branches, loop bodies, `match` arms,
  `with!` blocks) and the blocks' parameters are fast locals of the host frame
  (`store_kind` / `block_param_kind`, keyed on `UnitKind`). They used to be stored by
  name — and a function frame without `CO_OPTIMIZED` uses `func_globals` as its locals,
  so they leaked into the module's globals and every closure over them read the last
  call's value. `VarInfo::is_fast_value` cannot decide this: it looks at the scope
  lowering gave the variable, which is the block's own.
- The parameters of those blocks (`for!`, `with!`, `match` arms) get a Python name of
  their own (`x_0__`, set as `VarInfo::py_name`) from `BlockParamRenamer`
  (desugar_hir.rs), which runs before both backends. Under their own names they
  overwrote a parameter of the host frame called the same, and hid builtins.
- Lowering's `current_true_function_ctx` judges a scope by its kind, not by what it is
  lowering at the moment; otherwise captures inside a `for!` body are never recorded.

Regression file: `tests/should_ok/nested_closure.er` (run it on every Python version).
The two backends are compared end to end by `tests/transpile_diff.rs`: each program is
run through the bytecode backend and through the transpiled Python, and the outputs
must match.

### Operators implemented for several types

`C|<: Add(Nat)|` and `C|<: Add(Int)|` both define `__add__`, of which a Python class has
one. Each implementation gets a name of its own (`__add__Int__`):

- Lowering names them (`name_overloaded_operators`, kept in `MethodContext::overloads`)
  and notes on each `hir::BinOp` which one the type checker took (`BinOp::overload`: the
  first whose type accepts the right operand).
- `HIRDesugarer`, before both backends, makes such an operation a call of that method, and
  defines an `__add__` that chooses by the value. The latter is only for where the class is
  not known (`x + 1` with `x: T`): `x: Int` can hold a `Nat`, so the value does not say
  what was checked.
- The superclass's implementations count too. The name depends on the type alone, so an
  override has the name of what it overrides.

### Methods of glue patches

A method of a patch is compiled to a function, and `"a".rev()` to a call of it. Where only
the trait is known (`y: T` with `T <: Reverse`) the value has to say which function that is:

- `HIRDesugarer`, before both backends, decorates the members of a glue patch
  (`PatchDef::glue`) with `glue_patch__(trait, name, *bases)`, which enters them into a
  table, and turns `y.rev` into `glued__(y, trait, "rev").rev` (`lib/core/_erg_patch.py`).
- It does so for members whose `VarInfo::ctx` is a trait, builtin traits excepted: a call of
  a function that never sees a patch goes through `glued__` too, as the patch may be in a
  module compiled later.
- The patch whose base is closest to the class of the value wins, and an implementation in
  a subclass of the base wins over it.
- A public glue patch of an imported module counts too (`imported_glue_patches`). `"a".rev()`
  is then a member of the trait (`find_imported_glue_attrs`), not a call of the function,
  which is in a module that may have no name here.
- The methods of patches are registered before anything is lowered, like those of classes,
  but kept apart (`Context::undefined_patch_methods`): in its own module a patch is not in
  effect before its definition. Only a module inlined in an import cycle is shown them.
- Operators (`Impl := Eq`) are set on the class, where Python looks for them, unless the
  class has the operator already.

### Import cycles

If `a` imports `b` and `b` imports `a`, `b` is checked in the middle of `a`
(`lower_inline_module`), against a copy of the context of `a`. Functions and classes are
registered by then (`register_defs`). For the variables below the import,
`declare_forward_defs` (forward_def.rs) determines the types ahead of time in that copy: as
stated, or by checking the definition, unless it uses a function of the module (its type is
not complete, and a call would add to it).

`b` can use what `a` defines below the import (`Context::undefined_defs`) in functions only:
anything else is evaluated before `a` has defined it. `check_forward_refs` walks the HIR of
`b` for that. It has to know what is evaluated on import: `Inherit a.C` is, and so are
default arguments and the blocks of `if`, but not `Class {x = a.C}` or a type specification.

The body of a function counts where the function is called: `z = k()` is an error if `k` uses
`a.x`. What each function uses is kept in `SharedCompilerResource::function_uses` (by
`def_loc`, only for modules in a cycle), and `find_undefined_use` follows the calls, through
other modules as well. `a` itself is checked for calls of `b`'s functions that use what `a`
defines further down.

A function passed as an argument is evaluated if the callee calls the parameter: the search binds
the parameters to what is passed (`FunctionBody::params`), call by call, so `ap(() -> 1)` is not
blamed for another `ap(() -> a.x)`. Functions of modules out of the cycle are recorded from the
cached HIR once one is called. Of builtins only the names matter (`CALLERS`, `LAZY_CALLERS`,
`CONSUMERS`): `map(f, xs)` calls `f` if it is consumed on the spot, as in `list(map(f, xs))`. Not
followed: functions kept in a variable, a collection or an attribute before they are called, and
those passed to Python functions.

The main module can be in a cycle too. It goes by the path the user gave (`main.er`), while an
`import` resolves to a full path, so what an `import` was resolved to is passed through
`SharedModuleNames::path_of`: otherwise the main module is loaded once more, as another module.
At run time it is running already, and is never linked in: `import "main"` is
`__import__(__name__)` in the one `.pyc`, and `main_erg._main` in transpiled modules, which
`main.py` enters into `sys.modules` itself. Its name is `<module>`, also in the names of its
types, and is only found among the modules around (`get_namespace`).

### The transpiler's scopes

A multi-line `if` (a `match`, a lambda of several chunks, a multi-chunk definition) is
not an expression in Python, so the transpiler writes it as a function and calls it.
That function is emitted **where it is used** (`PyScriptGenerator::pending`, flushed by
`write_block` before each statement), not hoisted into the prelude at module level.
Hoisted, it could see none of the locals around it, which is why every definition
inside a block used to be written `global` — one variable per name for the whole
program, so a recursive call overwrote its caller's and closures made in a loop shared
one. A `lambda` cannot hold statements, so a one-chunk lambda that turns out to need
them becomes a function too.

### The transpiler's modules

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

### Names of modules

The name of a module is a prefix of the names of its types (`sub/deep.C`) and of the functions
of its patches, so a module has exactly one, and no other module has the same.
`SharedModuleNames` (erg_compiler/module/names.rs) gives it when the module is first imported:
its path from the directory of the main module (`sub/deep`; `sub/__init__.er` is `sub`), or what
the `import` says if it is not in there, or the full path if that is taken. Never derive it from
the text of an `import`: `"deep"` means different files in different directories, and
`get_namespace_path` has to find the module from any of them.

### Names of patches

A method of a patch is a function of the module that defines the patch (`::pat.Rev.twice`),
so the run-time value of a patch is that module (`HIRLinker::replace_patch`):
`Rev = pat.Rev` stores `pat`, and `Rev.twice("ab")` reads the function from it. The type tells
the two apart: the patch itself is a `Patch`, another name of it is a `{pat.Rev}`
(`Type::is_patch` is true for both). `"ab".twice()` with a patch of another module needs a
name of the patch in scope and is lowered to `Rev.twice("ab")` (`imported_patch` in lower.rs);
glue patches need no name.

### Bytecode Test Suites

```bash
# Run the same programs with every supported Python installed, or with those given
bash tests/bytecode/run_tests.sh [version or python_path]...

# Compare Erg vs CPython bytecode
bash tests/bytecode/compare_bytecode.sh <version or python_path> [test_name]
```

## ELS (Erg Language Server) Architecture

### Thread Structure

ELS runs about 17 threads once initialized:

| Thread | Location | Purpose |
|--------|----------|---------|
| `Server::run` | server.rs | Main message loop |
| `load_modules` | completion.rs | External module loading (auto-terminates) |
| `start_auto_diagnostics` | diagnostics.rs | Periodic diagnostics |
| `start_workspace_diagnostics` | diagnostics.rs | Initial workspace check (auto-terminates) |
| `start_client_health_checker_sender` | diagnostics.rs | Health check requests |
| `start_client_health_checker_receiver` | diagnostics.rs | Health check responses |
| watchdog | diagnostics.rs | Kills a server stuck in a message or a request |
| `els_dispatcher` | server.rs, multiplexer.rs | Owns every request channel's receiver; turns requests into jobs |
| `els_worker_{0..MAX_WORKERS}` | thread_pool.rs | Run the request handlers; each owns a `Server` clone |

There used to be one thread per LSP request type (three dozen). The request channels
are still one per type (`SendChannels`), but a single dispatcher drains them and queues
jobs on the pool, whose queue orders jobs by `RequestKind::priority`.

### Key Components

- **`Server<Checker, Parser>`**: Main LSP server struct, cloned once per pool worker
- **`SendChannels` / `ReceiveChannels`**: MPSC channels per request type, plus `wake`, rung after every send so the dispatcher looks
- **`WorkerMessage<P>`**: Either `Request(id, params)` or `Kill` for graceful shutdown
- **`ReceiverMultiplexer`** (multiplexer.rs): the dispatcher's view of all receivers; `recv_jobs` blocks on `wake`
- **`ThreadPool<T>` / `Job<T>`** (thread_pool.rs): `MAX_WORKERS` threads over a priority queue; `close()` lets them finish the queue and exit; a panicking job does not kill its worker
- **`Scheduler`**: Cancellation (`$/cancelRequest`) and the watchdog's view of running requests; `Server::execute_request` is the per-request protocol (register, acquire, cancel checks, answer)
- **`WaitableFlag`** (server.rs): `client_initialized` / `workspace_checked` / `builtin_modules_loaded`, waited on with a `Condvar` instead of polled
- **`Shared<T>`**: Thread-safe wrapper using `Arc<RwLock<T>>`

### Column units

Three units meet in ELS and only the text can tell them apart:

| Unit | Where |
|------|-------|
| `char` | the lexer's `Token::col_begin`/`col_end`, every `Location` and HIR node |
| UTF-16 code unit | every LSP `Position`/`Range` (what the client sends and gets) |
| byte | `FileCache::code` slicing |

They agree on ASCII and differ after a character outside the BMP (`𝒳`, emoji)
for char/UTF-16, or after any non-ASCII character for bytes. The rule: a
`Position`/`Range` in handler code is always LSP. Convert at the two boundaries
only: `Server::loc_to_range` / `loc_to_pos` / `abs_loc_to_range` /
`abs_loc_to_lsp_loc` turn a `Location` into what goes to the client, and
`FileCache::get_token*` / `HIRVisitor::get_min_expr` (and the other public
lookups) take an LSP position and convert it once (`FileCache::to_erg_pos`).
`util::char_range_of` and friends keep char columns and are only for those
lookups. Never build a `Position` from `col_begin()` in a handler; never index
`code` by a `character`. Only `.er` sources are converted: the declarations
of a `.py`/`.pyi` module carry the columns of the declaration text generated
from it, so their positions are passed through as they are. Regression tests:
`test_astral_char_*` in `crates/els/tests/test.rs`.

### Thread Termination

There are no kill channels or join handles. `Server::restart` closes the request
channels (`self.channels.close()` sends `Kill` on each and rings `wake`) and replaces
them; the dispatcher sees the `Kill`s, submits what was queued ahead of them, closes
the pool and exits, and the workers exit once the queue is empty. The two
client-health-checker threads and the auto-diagnostics thread watch a generation counter
(`flags.generation`, bumped by `restart`) and stop when it moves; `restart` starts new ones.
`crates/els/tests/test.rs::test_restart` covers a restart end to end.

`restart` replaces `Server::shared` and the completion cache, and does not clear them: a
thread in the middle of a check (`load_modules` takes seconds) would find the module graph
and the promises gone. It finishes with the old ones.

### Checks and requests at the same time

- A check takes the module out of `shared` (`get_checker`) until it is done, and the
  auto-diagnostics thread checks a file soon after any change. The version before is kept in
  `Server::previous`: look modules up with `Server::get_module` / `get_mod_ctx` /
  `get_visitor`, not with `shared.get_module`, or the request has an empty answer then.
- `x.` is a syntax error, so a check drops the chunk. `get_receiver_and_ctxs` looks for the
  receiver in `previous` too.
- Whoever calls `check_file` holds `check_lock`, taken before the code is read.
- Lock `shared.graph` once per function. A second read lock is a deadlock if another thread
  is waiting to write.

### Testing ELS

```rust
// Create fake client for testing
let mut client = Server::bind_fake_client();
client.request_initialize()?;
client.notify_initialized()?;
client.notify_open("tests/file.er")?;
let hover = client.request_hover(uri, line, col)?;
```

Use `#[exec_new_thread]` attribute for tests requiring large stack size.

Open files with `fixture(FILE_X)`, a copy that belongs to the test: `cargo test` runs all
tests in one process, and `VFS` (the contents of the files) is global.

## Claude Code Skills (Slash Commands)

| Skill | Usage | Description |
| ----- | ----- | ----------- |
| `/test` | `/test [crate or test_name]` | Run tests with `--features large_thread`. ELS uses nextest with retries |
| `/lint` | `/lint` | Run `cargo fmt --check` + `cargo clippy -D warnings`, fix issues |
| `/run-er` | `/run-er [--mode check\|lex\|parse\|native] <file>` | Execute or analyze Erg source files through compiler stages |
| `/ci-check` | `/ci-check` | Run full CI checklist locally (fmt → clippy → build → test) |
| `/build` | `/build [full\|els\|debug\|native\|release]` | Build with specific feature flag combinations |
| `/pipeline` | `/pipeline <feature>` | Trace how a language feature flows through the compilation pipeline |
| `/add-test` | `/add-test <ok\|err> <feature>` | Add a should_ok / should_err test case |
| `/error-msg` | `/error-msg <text or ErrorKind>` | Find, explain, or edit error messages across all languages |
| `/pyinterop` | `/pyinterop <module or issue>` | Debug Python interop issues (pyimport, .d.er stubs, module resolution) |
| `/pyver` | `/pyver <ver> [compile\|run\|test\|dis\|compare\|opcodes] [file]` | Compile and test against a specific Python version (3.11-3.15 via uv) |

## Claude Code Agents (Task Subagents)

| Agent | When to Use |
| ----- | ----------- |
| `erg-type-explorer` | Explore type inference, subtyping, type checking implementation |
| `els-debugger` | Debug ELS (Language Server) issues, LSP features, threading, test failures |
| `ast-analyzer` | Analyze AST/HIR node structures, parsing, and desugaring |
| `native-compiler` | Debug/develop the native compiler (Galois) — LLVM codegen, type mapping, linking |
| `bytecode-codegen` | Debug Python bytecode generation — opcode versioning, cache entries, stack layout, .pyc format |
| `pyinterop-debugger` | Debug Python interop — pyimport, .d.er stubs, module resolution, untyped imports |
| `Explore` | Broad codebase exploration (when 3+ queries are needed) |
| `Plan` | Design implementation plans for new features |

## Native Compiler (Galois)

Experimental LLVM-based native compiler. Crate: `crates/erg_native/`, feature flag: `gal`.

**Not on `experimental`**: the crate lives on `main` and `feat-native`. On this branch the `gal`
feature exists but only defines the `GAL` constant, so everything below describes those branches.

```text
Source → Parser → AST → Lowering → HIR ──┬──→ PyCodeGenerator → .pyc (default)
                                          └──→ LLVMCodeGenerator → LLVM IR → .o → ELF (native)
```

### Currently Supported

- Int/Nat/Float/Bool/Str literals
- Binary operators (+, -, *, /, //, %, <, >, <=, >=, ==, !=)
- Unary operators (-, not)
- Variable definitions and access (alloca/store/load)
- `print!` function (printf-based, type-dispatched format strings)
- `if!`/`if` conditional expressions (LLVM basic block branching with phi nodes)
- `for!`/`for` Range-based loops (counter variable with alloca/store/load, supports `..`, `..<`, `<..`, `<..<`)
- `while!` loops (condition thunk re-evaluation per iteration)
- TypeAsc (type ascriptions are transparently skipped)

### Native Compiler Key Files

| File | Purpose |
| ---- | ------- |
| `src/lib.rs` | `NativeCompiler` (`Runnable` impl), `build_hir()`, `compile_to_native()` |
| `src/codegen.rs` | `LLVMCodeGenerator`: HIR → LLVM IR (emit_expr, emit_binop, emit_if, etc.) |
| `src/types.rs` | Erg Type → LLVM type mapping, `base_type()`, `is_*_type()` |
| `src/builtins.rs` | `print!` → printf (type-based format strings) |
| `src/error.rs` | `NativeCompileError` (Unsupported, Undefined, TypeMismatch, Link, LLVM) |
| `src/linker.rs` | `emit_object_file()` + `link_executable(cc)` |

### Testing

```bash
cargo test -p erg_native  # large_thread via dev-dependency
```

### Key Pitfalls

- Erg types are often wrapped in Refinement types (e.g., `"hello"` → `{"hello"}` refining `Str`) → use `base_type()` to unwrap
- Comparison operators return `Type::Guard` (for type narrowing), not `Bool` → `base_type()` maps Guard → Bool
- Linux requires `RelocMode::PIC` (PIE requirement)
- All inkwell builder methods return `Result` → wrap with `.map_err()`
