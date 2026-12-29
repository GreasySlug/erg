---
paths:
  - "crates/erg_native/**"
---

# Native compiler (Galois)

Experimental LLVM-based native compiler. Crate: `crates/erg_native/`, feature flag: `gal`.

**Not on `experimental`**: the crate lives on `main` and `feat-native`. On this branch the `gal`
feature exists but only defines the `GAL` constant, so everything below describes those branches.

```text
Source → Parser → AST → Lowering → HIR ──┬──→ PyCodeGenerator → .pyc (default)
                                          └──→ LLVMCodeGenerator → LLVM IR → .o → ELF (native)
```

## Currently Supported

- Int/Nat/Float/Bool/Str literals
- Binary operators (+, -, *, /, //, %, <, >, <=, >=, ==, !=)
- Unary operators (-, not)
- Variable definitions and access (alloca/store/load)
- `print!` function (printf-based, type-dispatched format strings)
- `if!`/`if` conditional expressions (LLVM basic block branching with phi nodes)
- `for!`/`for` Range-based loops (counter variable with alloca/store/load, supports `..`, `..<`, `<..`, `<..<`)
- `while!` loops (condition thunk re-evaluation per iteration)
- TypeAsc (type ascriptions are transparently skipped)

## Native Compiler Key Files

| File | Purpose |
| ---- | ------- |
| `src/lib.rs` | `NativeCompiler` (`Runnable` impl), `build_hir()`, `compile_to_native()` |
| `src/codegen.rs` | `LLVMCodeGenerator`: HIR → LLVM IR (emit_expr, emit_binop, emit_if, etc.) |
| `src/types.rs` | Erg Type → LLVM type mapping, `base_type()`, `is_*_type()` |
| `src/builtins.rs` | `print!` → printf (type-based format strings) |
| `src/error.rs` | `NativeCompileError` (Unsupported, Undefined, TypeMismatch, Link, LLVM) |
| `src/linker.rs` | `emit_object_file()` + `link_executable(cc)` |

## Testing

```bash
cargo test -p erg_native  # large_thread via dev-dependency
```

## Key Pitfalls

- Erg types are often wrapped in Refinement types (e.g., `"hello"` → `{"hello"}` refining `Str`) → use `base_type()` to unwrap
- Comparison operators return `Type::Guard` (for type narrowing), not `Bool` → `base_type()` maps Guard → Bool
- Linux requires `RelocMode::PIC` (PIE requirement)
- All inkwell builder methods return `Result` → wrap with `.map_err()`
