---
paths:
  - "crates/erg_compiler/codegen*.rs"
  - "crates/erg_compiler/desugar_hir.rs"
  - "crates/erg_compiler/transpile.rs"
  - "crates/erg_compiler/lower.rs"
  - "crates/erg_compiler/hir.rs"
  - "crates/erg_compiler/varinfo.rs"
  - "crates/erg_compiler/ty/codeobj.rs"
  - "crates/erg_compiler/context/mod.rs"
  - "crates/erg_compiler/context/register.rs"
  - "crates/erg_compiler/context/inquire.rs"
  - "crates/erg_compiler/lib/core/_erg_patch.py"
  - "crates/erg_compiler/lib/core/_erg_control.py"
  - "tests/should_ok/nested_closure.er"
---

# Closures, overloaded operators and glue patches

## Closures (cells)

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

## Operators implemented for several types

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

## Methods of glue patches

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
