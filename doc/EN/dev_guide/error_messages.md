# How error messages are made

This page is for someone who wants to improve a message of the compiler, or add one.
It says what a message consists of, where each part comes from in the code, and what
makes a message good. [errors.md](../compiler/errors.md) is the other side: what the
messages mean to the person who gets them.

## The parts of a message

```console
Error[#3270]: File a.er, line 2, <module>            <- header

2 | print! f("a")                                     <- the code
  :          ---                                      <- the pointer
  :            |- expected: Int                       <- sub-messages
  :            |- but found: Str (the value "a")
  :            `- ...                                 <- the hint, always last

TypeError: the type of f::x (the 1st argument) is mismatched    <- kind and main message
```

| Part | Type | Notes |
| --- | --- | --- |
| everything | `ErrorCore` (erg_common/error.rs) | `sub_messages`, `main_message`, `errno`, `kind`, `loc` |
| pointer, sub-messages, hint | `SubMessage` | one per place the error points at; an error may have several |
| kind | `ErrorKind` | `TypeError`, `NameError`, ... The names follow Python's where there is one |
| file, `<module>::f` | `CompileError` (erg_compiler/error/mod.rs) | wraps the core with the `Input` and `caused_by`, the scope the error was found in |

`TyCheckError`, `LowerError`, `EvalError`, `EffectError` and `OwnershipError` are all the
same type, `CompileError`; the names only say which phase speaks. The parser has its own,
`ParseError` (erg_parser/error.rs), which is the core alone: it knows no scope yet.

The number in the header (`errno`) is `line!()` at the place the error was made. It is
not a stable code and means nothing to a user, but it tells a developer where to look
when the same constructor is called from twenty places: `#3270` is line 3265 of one of
the files that call it.

## Where a message is written

The text is not written where the error is found. Each kind of error has a constructor
that takes the facts and returns the error:

```rust
// crates/erg_compiler/error/lower.rs
pub fn reassign_error(input: Input, errno: usize, loc: Location, caused_by: String, name: &str) -> Self
```

```rust
// where it is found (crates/erg_compiler/context/register.rs)
Err(TyCheckErrors::from(TyCheckError::reassign_error(
    self.cfg.input.clone(),
    line!() as usize,
    ident.loc(),
    self.caused_by(),
    ident.inspect(),
)))
```

| File | Errors of |
| --- | --- |
| crates/erg_parser/error.rs | the lexer and the parser |
| crates/erg_compiler/error/lower.rs | names, attributes, definitions, imports, visibility |
| crates/erg_compiler/error/tycheck.rs | types: mismatches, arguments, subtyping, traits |
| crates/erg_compiler/error/eval.rs | compile-time evaluation |
| crates/erg_compiler/error/mod.rs | effects, ownership, and the helpers the others share |
| crates/erg_compiler/context/hint.rs | hints that need the type checker to work out |

So to change the wording of a message, find its constructor (`/error-msg <text>` does
the search); to change when it is raised, find the callers of the constructor.

## Four languages

Every sentence is written four times, and the language is chosen when the compiler is
built (`--features japanese`), not when it runs:

```rust
switch_lang!(
    "japanese" => format!("{found}という変数は定義されていません"),
    "simplified_chinese" => format!("{found}未定义"),
    "traditional_chinese" => format!("{found}未定義"),
    "english" => format!("{found} is not defined"),
)
```

English comes last and is what the tests see. A message that is added in English only
does not compile in the other three, which is the point: `cargo check --features japanese`
(and `simplified_chinese`, `traditional_chinese`) before a commit. See
[i18n_messages.md](./i18n_messages.md).

## What a good message says

A message answers three questions, in this order of importance.

1. **Where.** `loc` decides what the pointer underlines. Point at the smallest thing that
   is wrong: the argument, not the call.
2. **What.** The main message states the fact in the user's terms. `f takes 1 argument`,
   not `subr.non_default_params.len() < pos_args.len()`. Name things as they are written
   in the source: `C.new`, not the HIR node with its types (`callee_name` in
   context/inquire.rs does this).
3. **What to write instead**, when the compiler can know. That is the hint.

The rules that follow from them:

* **The main message is a fact; the hint is advice.** A fact about the place pointed at
  that is neither (the signature of the callee, for instance) is a *note*:
  `err.core.push_note(...)` puts it under the pointer without taking the place of the hint.
* **A hint shows code**, in backquotes, that works when it is typed in. Every piece of
  code a hint suggests is run by `tests/should_ok/foreign_keyword.er`; add yours there.
  A hint that does not compile sends the reader the wrong way with the compiler's
  authority behind it.
* **Use `did_you_mean`** (erg_common/error.rs) for "you wrote X, Y exists": it is
  translated once and looks the same everywhere.
* **Show types the way they are read.** Three helpers in error/mod.rs:
  * `describe_found_type`: a literal has a type of its own (`"a"` is a `{"a"}`). Shown raw,
    `expected: Int, but found: {"a"}` reads as something exotic; `Str (the value "a")` is
    the fact.
  * `Type::into_readable`: a type that is still being inferred is a pair of bounds, and
    `Nat..Obj` (at least `Nat`, at most anything) is to be read as `Nat`.
  * `type_name`: a class of the file being compiled is `<module>::C` in full and `C` to
    the reader.
* **One mistake, one error.** `def f(x):` is one mistake, although `def`, `f` and `x` are
  three undefined names. When an error makes the ones after it certain, do not report
  them (`lower_call` stops at a callee that `foreign_keyword_hint` knows).
* **Do not guess silently.** If the hint is a guess, say it as a question (`Do you mean ...?`).
* **A hint that costs something is skipped** when `cfg.fast_error_report` is set (the
  language server asks for errors on every keystroke): check it before a search.

## Adding a hint for a common mistake: a walk-through

`x = 1` followed by `x = 2` used to say only `variable x cannot be assigned more than
once`. That is true and leaves the reader where they were: someone who wrote it wants
to change `x`, and the message does not say how.

1. Reproduce it and read the header: `Error[#2921]`, so line 2921 of a file that calls a
   constructor; the main message leads to `reassign_error` in error/lower.rs.
2. The constructor made its sub-message with `SubMessage::only_loc(loc)`: a pointer and
   nothing else. Change it to `SubMessage::ambiguous_new(loc, vec![], Some(hint))`.
3. Write the hint in the four languages. It says why (a variable does not change) and
   what to write (`x = !0`, `x.update! n -> n + 1`).
4. Put the suggested code into `tests/should_ok/foreign_keyword.er`, and the mistake
   into a file under `tests/should_err/` with the hint expected:

   ```rust
   #[test]
   fn exec_foreign_keyword_err() -> Result<(), ()> {
       expect_error_hints(
           "tests/should_err/foreign_keyword.er",
           vec![Some("..."), None],
       )
   }
   ```

   `expect_error_hints` (tests/common/mod.rs) checks the number of errors and the hint of
   each, in order; `expect_error_location_and_msg` checks where an error points and its
   main message. Styles (colors) are stripped before comparing.
5. `cargo check --features japanese`, then the other two languages.
6. Add the case to [errors.md](../compiler/errors.md) if it is one a newcomer will meet.

## When the error is not found where it is made

The type checker often learns that something is wrong far from the place the user has
to change. `1 + "a"` fails inside the unification of a type variable of `+`; what comes
out of there is "`Str` is not a supertype of `Nat`", which is correct and useless. The
caller that knows the context rewrites it: `substitute_pos_arg` (context/inquire.rs)
catches the errors of `sub_unify` and makes a `type_mismatch_error` that names the callee,
the parameter and the argument. If a message is vague, look for the nearest caller that
knows what the user wrote, and make the error there.
