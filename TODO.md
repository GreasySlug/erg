# TODOs

- [ ] Implement the specification
  - [x] Control flow
    - [x] if/if!
    - [x] match/match!
    - [x] for!
      - [x] code generation
    - [x] while!
      - [x] code generation
  - [x] operator
    - [x] + (binary/unary)
    - [x] - (binary/unary)
    - [x] *
    - [x] /
    - [x] ** (power)
    - [x] % (modulo)
    - [x] comparison
    - [x] ! (mutation)
    - [x] .. (range)
  - [x] Pattern-matching
    - [x] Variable Pattern
    - [x] Literal Pattern
    - [x] List Pattern
    - [x] Tuple Pattern
    - [x] Record Pattern
    - [x] Data Type Pattern
    - [x] Refinement Pattern
  - [x] Function call
    - [x] Positional arguments
    - [x] Keyword arguments
    - [x] Variable length arguments
  - [x] List literal
  - [x] Record literal
  - [x] Set literal
  - [x] Dict literal
  - [x] Tuple literal
  - [x] Variable visibility
  - [x] Raw identifier
  - [x] Lambda function
    - [x] lambda function with indentation
  - [x] do/do!
  - [x] Function/Procedure definition
    - [x] Positional arguments
    - [x] Variable length arguments
    - [x] Keyword arguments
  - [x] Constant definition
    - [x] Simple constant definition
    - [x] Cyclicity check
  - [x] Method definition
    - [x] Simple method definition
    - [x] Trait implementation
  - [x] Mutable composite types written with a postfix `!` (`[Int; N]!`, `{Int; N}!`, `{Str: Int}!` as the documentation writes them: the `!` is moved onto the name, `List!(Int, N)`), in a type specification and wherever a type is expected (`Class [Int; 3]!`). Not in a value position, where the `!` stays the mutation operator, so a type alias is written `V = List!(Int, 3)`
    - [x] Settled, so that they are not raised again: a list's length is a *lower* bound (`[Int; 2] :> [Int; 3]`), so `set!` refusing to shorten is what keeps it and `l[2]` on a `List!(Int, 2)` is conservative rather than wrong; `Float!`'s methods do work, on a `Float` (`1.0f64`) rather than the `Ratio` a plain `1.0` is, and `Float` implements no `Eq` for either to use; `Dict!`'s `update!` is Python's `dict.update`, which merges, and `set!` is the replacement; `{I: Int! | I >= 0}` is rightly refused where a `Nat!` is expected, since a `Nat!` rejects a negative on `set!` and an `Int!` does not
    - [ ] Mutable enum types (`{0, 1}!`): no representation yet. A refinement over a mutable base (`{I: Nat! | I == 0 or I == 1}`) is the candidate; what is missing is that `update!`/`set!` take their parameter from the base class, so the predicate is not enforced, and that widening such a refinement to its base would launder it
    - [x] A mutable object is invariant while it is borrowed (`ref! x: Int!` refuses a `Nat!`, `ref! x: Cell!(Obj)` a `Cell!(Nat)`), and so is what the ownership checker does not see being moved (`p.x`, `xs[0]`). One that is moved can be widened; a builtin cell is converted on the way, as by `as`
    - [x] That conversion is made for arguments, returned values and `as`
    - [x] Where only the value tells whether it is a cell (a `Nat! or NoneType` passed as an `Int! or NoneType`), or it is a function that returns or takes one (a `() -> Nat!` passed as a `() -> Int!`), the conversion is made at run time
  - [x] Type definition
    - [x] Class definition
    - [x] Trait definition
    - [x] Structural trait definition
    - [x] Polymorphic class definition (`C|T| = Class ...`, `C T = Class ...`, `C(T).` / `C.` methods)
    - [x] Polymorphic trait definition (`Tr|T| = Trait ...`, `Tr T = Trait ...`, `C|<: Tr(Int)|.` impls, `|A <: Tr(T)|` bounds)
  - [x] Patch definition
    - [x] Glue Patch definition
    - [x] Two patches defining one method for one type: an error that says to call it through the patch (`P1.foo(1)`); a patch of a subtype takes precedence
    - [x] `Del` of a patch method (`Del P1.foo`)
  - [x] Range object
  - [x] Decorator
  - [x] Comprehension
    - [x] List
    - [x] Dict
    - [x] Set
    - [x] Tuple
  - [x] Pipeline operator
  - [x] ? operator (error propagation; the error type must be `NoneType`, `Error` or a subtype of `BaseException`)
  - [x] Multi-line string
  - [x] String interpolation
  - [x] Multi-line comment
- [ ] Complete the type inference system
  - [x] Type variable
    - [x] Dependent type variable
    - [x] Polymorphic type variable (`id|Int|`)
  - [x] Mutable type
    - [x] Dependent mutable method
  - [x] Projection type
    - [x] Projection call type
  - [x] Subtyping
    - [x] Structural subtyping
      - [x] Refinement subtyping
    - [x] Nominal subtyping
  - [x] Module system
    - [x] Load Builtin Module
      - [x] `math`
      - [x] `random`
      - [x] `importlib`
      - [x] `io`
      - [x] `socket`
      - [x] `sys`
      - [x] `time`
    - [x] Load User Module
    - [x] Recursive module
    - [x] Visibility check
  - [x] Patching
- [x] Implement a side-effect checker
  - [x] procedure call
  - [x] mutable type
- [x] Implement reference types (for methods)
- [x] Implement an ownership checker
  - [x] Implement a move checker
  - [x] Implement a borrow checker
  - [x] Implement a cycle-reference detector
- [ ] Implement a compile-time evaluator
  - [x] Builtin (Compile-time) operators
  - [x] Compile-time operator (a user-defined operator is run on instances built at compile time by the class's constructor; so is any pure method of the class)
    - [ ] Operators and methods of a polymorphic class (`C|T| = Class ...`; only monomorphic classes are folded)
  - [x] Compile-time function (user-defined const functions: default/variadic parameters, recursion, `match`, nested definitions)
- [x] Maintain unit tests
- [ ] Make code readable
  - [ ] Add docs comments to every functions/methods
  - [x] Replace `Parser` (one precedence-climbing `try_reduce_expr_prec`, in place of the two shift-reduce loops)
- [ ] Make error messages more readable
  - [x] Add hints that say what was likely meant (the items of `doc/EN/compiler/TODO_hint.md`, `TODO_recov_suggest.md` and `TODO_warn.md`)
  - [ ] Include a URL with detailed information in hints
  - [x] Multiple error points indication
  - [ ] Support for languages other than English
    - [x] Japanese
    - [x] Simplified Chinese
    - [x] Traditional Chinese
- [x] Create a playground
- [ ] Develop the development environment
  - [x] Implement LSP (Language Server Protocol)
  - [x] Implement a syntax highlighter (REPL/debugger built-in)
  - [ ] Implement a package manager (the `pack` subcommand delegates to the external [poise](https://github.com/erg-lang/poise))
  - [ ] Implement a virtual environment manager (`env` subcommand)
  - [x] Prepare an installer for each platform
  - [ ] Implement a compiling server
- [ ] Maintain documentations
  - [x] I18n
  - [ ] Write educational materials to learn Erg while creating applications (e.g. CLI chess game -> GUI chess game, calculator -> toy language)
- [ ] Develop Dyne (CPython compatible VM)
- [ ] **Undetermined** Develop Kayser (WebAssembly backend)
- [ ] Develop Gal (LLVM backend)

## Known bugs

Last checked at `df1a01d2`. Remove an entry when it is fixed, and leave a regression test instead.

- [ ] In a module that is imported in a cycle, the type of what a method returns is not known if the method does not state it. The call itself passes, but an attribute of the result is an error. Workaround: state the type (`inc(self): module.C = ...`)

  ```python
  # main.er
  b = import "b"
  .C = Class { .n = Int }
  .C.
      inc self = module.C.new { .n = self.n + 1 }
  print! b.f(.C.new { .n = 1 })
  # b.er
  a = import "main"
  .f(x: a.C) = x.inc().n  # AttributeError: cannot access attribute n of an object whose type is not known
  ```

- [ ] A tuple pattern in an arm of `match` is taken for two parameters: `match x: (a, b) -> a + b` is "the number of parameters is mismatched". A list pattern works.
- [ ] A list pattern nested in a list pattern of a parameter (`f [a, [b, c]] = a + b + c`) is a type error at the call.
- [ ] `**` associates to the left (`2 ** 3 ** 2` is 64, Python has 512), and `-2 ** 2` is 4: a sign in front of a literal is part of the literal.
- [ ] A binary operator at the end of a line does not continue the expression inside brackets (`[1 +⏎ 2]` is "array is not closed").
- [ ] An attribute of a record that is a function cannot be called: `r = {f = x -> x + 1}; r.f(1)` is a `VisibilityError`.
- [ ] `Float` is independent of `Ratio`, `Int` and `Nat` by design: `x + 1`, `x > 1`, `math.pi * 2` are refused ("Float and Nat cannot be mixed"), and `float(1)`/`int(x)` convert. Left of it: through a function with a parameter without a type (`f x = x + 1`, then `f(2.0f64)`) the message is still "Float does not implement Add(Complex)"; `math.sqrt(4)` takes a `Nat`.
- [ ] `x != None` is refused for `x: C or NoneType` if `C` has no `Eq` (`m = re.match(...)`; `m in re.Match` is the way around).
- [ ] An override may narrow a parameter that the superclass declared as itself: with `join(self, o: Base)` in `Base`, `@Override join(self, o: Kid)` passes, since the type no longer tells `Base` from `Self`. A return type that was inferred is not compared at all.
- [ ] A type alias that is private to its module can be used from outside in a type specification (`a: b.M = 1`), as a private class can.
- [ ] If `__exit__` swallows an exception, the value of `with!` is `None`, whatever its type says.
- [ ] Builtins that refuse valid calls: `sorted(xs, reverse := True)` and `key :=` (it is folded at compile time, which knows neither), `pow(2, 10, 1000)`, `map(f, xs, ys)`, `"abc".startswith(("a", "b"))`.
- [ ] Declarations of the standard library still missing: most of `asyncio` (locks, queues, the event loop), `socket` constants, `enum` (`unique`, `member`, `verify`), `inspect`, `logging.captureWarnings`.
- [ ] The type of the parameter of a `with!` block has nothing to do with the object: `with! lock, x => x.foo` needs an annotation (`(d: Str) =>` for `tempfile.TemporaryDirectory!()`), and a wrong one is accepted. `ContextManager` does not say what `__enter__` returns.
- [ ] An overload with type variables is not chosen if a later one takes any arguments (`resolve_overload` asks `subtype_of` of the quantified type first). `functools.partial` returns `(*args: Obj, **kwargs: Obj) -> Obj` for that reason.
- [ ] The constructors of the builtin exceptions take no message: `ValueError("a")` is "takes 0, but 1 was passed".
- [ ] An attribute of an `Obj` that a builtin class has as well is refused: `parser.parse_args!().name` is "cannot determine the type of attribute .name", `.num` works.
- [ ] A `Ratio` is refused where Python wants a number: `time.sleep! 0.1` and `statistics.mean([1.5])` need `0.1f64`.
- [ ] In the body of a function, a comparison still narrows a parameter without a type to the class of the literal: after `if n <= 1` it is `{_: Nat | _ <= 1}`, and in the other branch `{1}`, the bound the comparison gave it. With a type (`n: Ratio`) the range is narrowed only, and the type of a call (`f(2.5)`) is right. Taking the type variable for the base of the guard makes it a bound of itself (`[i | i <- 1..5 | i <= 3]` hits the recursion limit).
- [ ] The arms of a `match` on a parameter without a type do not determine the parameter: `g n = match n: 0 -> 0; 1 -> 1; m -> m - 1` is `|L <: Sub(R)|(n: Obj) -> L.Output`, with `L` bound to nothing.
- [ ] A recursive function that adds two calls of itself, with a list in the other branch (`if n <= 0, do: [n], do: f(n - 1) + f(n - 1)`), gets `List({_: Never | _ <= 0}, 1 + M)`.
- [ ] `(1..10).iter().filter(i -> i > 5)` is refused: the element type of the range is taken to be its two ends. `.map` on the same iterator and `filter(f, 1..10)` work.
- [ ] Closures without annotations kept in a list get a nonsense parameter type: `[(x -> x + i) | i <- [0, 1, 2]][0](10)` is "expected Never", `fs = [mk(1), mk(2)]; fs[0](10)` likewise.
- [ ] In the REPL a block that ends in a definition is evaluated at once (`g a =` then `b = a + 1` is "cannot define a variable at the end of a block"), so a function of several lines cannot be entered (`check_code_completeness` in parse.rs).
- [ ] Warnings of `erg file.er` go to stdout, coloured even when it is not a terminal and with `NO_COLOR`; `cannot read 'x.er'` and `invalid argument` go to stdout too. `erg file.er a b` is refused though `--help` says arguments are passed to the script, and with `--` the script sees `-c` as `sys.argv[0]`.
- [ ] `{x = 1; .x = 2}` is accepted (the documentation says it is a syntax error); the transpiled program fails on the duplicate field.
- [ ] `sum` accepts what cannot be added (`sum(["a", "b"])`) and `sorted` what cannot be ordered. Bounding them (`Num`, `Ord`) was tried and reverted: `Float` is `PartialOrd` only, and the result of `sum` lost its `Add`. `zip` takes two iterables only, since an overload makes a list literal passed to it lose its expected type.
- [ ] An overloaded function is chosen by keyword arguments only if they follow the positional ones in the order of the parameters: `o.f(y := "a", x := 1)` finds no overload.
- [ ] `round(1.25, 1)` is `6/5` (the literal is a `Ratio`), where Python has `1.2`.
- [ ] The documentation (`doc/EN/syntax`) describes much that does not exist or works differently: `Float` literals written `1.0`, `for` without `!`, `...rest` patterns, constant patterns in `match`, `yield!`, the `try!:` block, set operators `or`/`and`/`not`, `x |> g |> f()`. Of 335 code blocks 87 run.
