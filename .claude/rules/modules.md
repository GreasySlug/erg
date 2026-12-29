---
paths:
  - "crates/erg_compiler/module/**"
  - "crates/erg_compiler/forward_def.rs"
  - "crates/erg_compiler/link_hir.rs"
  - "crates/erg_compiler/build_package.rs"
  - "crates/erg_compiler/lower.rs"
  - "crates/erg_compiler/context/mod.rs"
  - "crates/erg_compiler/context/register.rs"
  - "crates/erg_compiler/context/inquire.rs"
---

# Modules: import cycles and names

How the transpiler lays out modules, and how local Python modules are named, is in
`.claude/rules/transpiler.md`.

## Import cycles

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

## Names of modules

The name of a module is a prefix of the names of its types (`sub/deep.C`) and of the functions
of its patches, so a module has exactly one, and no other module has the same.
`SharedModuleNames` (erg_compiler/module/names.rs) gives it when the module is first imported:
its path from the directory of the main module (`sub/deep`; `sub/__init__.er` is `sub`), or what
the `import` says if it is not in there, or the full path if that is taken. Never derive it from
the text of an `import`: `"deep"` means different files in different directories, and
`get_namespace_path` has to find the module from any of them.

## Names of patches

A method of a patch is a function of the module that defines the patch (`::pat.Rev.twice`),
so the run-time value of a patch is that module (`HIRLinker::replace_patch`):
`Rev = pat.Rev` stores `pat`, and `Rev.twice("ab")` reads the function from it. The type tells
the two apart: the patch itself is a `Patch`, another name of it is a `{pat.Rev}`
(`Type::is_patch` is true for both). `"ab".twice()` with a patch of another module needs a
name of the patch in scope and is lowered to `Rev.twice("ab")` (`imported_patch` in lower.rs);
glue patches need no name.
