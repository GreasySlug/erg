# Erg Compiler Errors

This page says how to read what the compiler reports, and what each kind of error
means, with the code that causes it and the code that fixes it. The messages shown
are what the compiler prints (in English; see [build features](../dev_guide/build_features.md)
for the other languages).

If you want to change a message or add one, see
[How error messages are made](../dev_guide/error_messages.md).

## Reading a message

```python
add(a: Int, b: Int) = a + b
print! add(1, "a")
```

```console
Error[#3270]: File read.er, line 2, <module>

2 | print! add(1, "a")
  :               ---
  :                 |- expected: Int
  :                 `- but found: Str (the value "a")

TypeError: the type of add::b (the 2nd argument) is mismatched
```

Read it from the bottom.

* **The last line** is the kind of the error (`TypeError`) and what is wrong, in one
  sentence. `add::b` is "the `b` of `add`".
* **The code and the line of `-` under it** are where. The compiler underlines the
  smallest piece of code that is wrong: here the argument, not the whole call.
* **The lines that start with `|-`** are facts about that place.
* **The line that starts with `` `- ``**, the last one under the code, is a fact too
  when the lines above it are (`expected` and `found` go together), and otherwise the
  *hint*: what the compiler thinks you meant, or what to write instead. A hint that
  shows code shows code that works.
* **The first line** says where again, for tools: the file, the line, and the scope
  (`<module>` is the top level of the file, `<module>::f` is inside `f`). The number
  after `Error` identifies the place in the compiler that reported the error; quote it
  when you report a bug in the compiler, and ignore it otherwise.

Two things about the order of errors:

* A syntax error is reported alone. Until the file can be read, nothing else can be
  checked, so fix it and compile again to see the rest.
* Otherwise fix the first error first. A later one is often a consequence of it.

## How types are shown

Most messages name a type. A few of them look unfamiliar the first time.

| In a message | Means |
| --- | --- |
| `Str (the value "a")` | a `Str`, and the compiler knows which one. A literal has a type of its own, written `{"a"}`: the type whose only value is `"a"` |
| `{1, 2, 3}` | an *enumeration type*: one of these values. `[1, 2, 3]` is a `List({1, 2, 3}, 3)` |
| `List(Int, 3)` | what `[Int; 3]` stands for: a list of three `Int` |
| `Nat` | an `Int` that is not negative. `1` is a `Nat`, `-1` is not |
| `Int!` | a mutable `Int`: an object that can be changed after it is made (`!1`) |
| `() -> Int` | a function that takes nothing and returns an `Int` (`=>`: a procedure) |
| `Int or NoneType` | either of the two |
| `?T`, `?123` | a type that is not known yet |
| `Nat..Int` | a type that is being inferred: at least a `Nat`, at most an `Int` |

That a literal has its own type is what lets the compiler report `xs[3]` on a list of
three elements before the program runs. See [refinement types](../syntax/type/12_refinement.md).

## Coming from Python

Erg looks like Python and several things you would write out of habit do not exist.
They are not keywords here, so the compiler sees an undefined name, and says what Erg
has for it:

```python
def double(x):
    return x * 2
```

```console
Error[#1447]: File name1.er, line 1, <module>

1 | def double(x):
  : ---
  :   `- Erg has no `def`: define a function as `f x = x + 1` (a procedure, which may have side effects, as `p! x = ...`)

NameError: def is not defined
```

| Python | Erg |
| --- | --- |
| `def f(x): return x + 1` | `f x = x + 1`. There is no `return`: the value of a block is its last expression |
| `def p(x): print(x)` | `p! x = print! x`. What has side effects is a *procedure*, and its name ends in `!` |
| `lambda x: x + 1` | `x -> x + 1` |
| `class C: ...` | `C = Class {x = Int}` |
| `if c: a` `else: b` | `if c, do a, do b`. A branch is a block: `do` makes one. With side effects, `if! c, do! a, do! b` |
| `elif`, `match` | `match x:` with one `pattern -> value` on each of the next lines |
| `for x in xs:` | `for! xs, x =>` and the body indented on the next lines |
| `while c:` | `while! do! c, do!:` and the body indented on the next lines |
| `break`, `continue` | none. State when the loop goes on in the condition of `while!` |
| `pass` | `None` |
| `x = 1` then `x = 2` | a variable does not change. `x = !1`, then `x.update! n -> n + 1` |
| `x += 1` | `x.update! n -> n + 1` (or `x.inc!()`), with `x = !0` |
| `obj.attr = v` | `obj.attr.update! _ -> v`, the attribute having a mutable type (`Int!`) |
| `xs[0] = v` | `xs.update_nth! 0, _ -> v`, with `xs = ![1, 2]` |
| `len(xs)` | the same: `len` is a function here too, not a method |
| `'text'` | `"text"`. `'...'` is a name that may contain any character, not a string |
| `try` / `except` / `raise` | an error is a value (a `Result`), handed on to the caller with `?`; `panic "..."` stops the program |
| `from m import a` | `{a;} = import "m"` (`pyimport` for a Python module) |
| `None`, `True`, `False` | the same |

See also [Tips for migrating from Python](../migration_from_py.md).

## Errors

### SyntaxError

The file cannot be read as Erg. Reported alone (see above).

```python
count = !0
count += 1
```

```console
Error[#1415]: File syn1.er, line 2,

2 | count += 1
  :       --
  :        `- a variable is never assigned twice. Make the object mutable (`count = !0`) and update it in place: `count.update! n -> n + 1`

SyntaxError: Erg has no `+=`
```

```python
count = !0
count.update! n -> n + 1
```

The ones a newcomer meets:

| Message | Cause |
| --- | --- |
| ``Erg has no `+=` `` | an augmented assignment (`+=`, `-=`, `*=`, ...) |
| `cannot assign to an attribute` / `an element` | `obj.x = 1`, `xs[0] = 1`. `=` defines a variable; it does not change an object |
| `the string is not closed` | the closing `"` is missing. A string of several lines is enclosed in `"""` |
| `unexpected indent` | a line is indented, and the line before it does not start a block (it does not end in `=`, `->`, `=>` or `:`) |
| `invalid indent` | a line is indented less than the block it was in, and matches none of the blocks around it |
| `... is not closed with a )` | a missing `)`, `]` or `}` |
| `invalid syntax` | everything else: look at what is underlined |

### NameError

A name is used that is not defined, at least not where it is used.

```python
total = 10
print! totl
```

```console
Error[#1447]: File name2.er, line 2, <module>

2 | print! totl
  :        ----
  :           `- Do you mean `total`?

NameError: totl is not defined
```

Causes other than a misspelling:

* A keyword of another language: see [Coming from Python](#coming-from-python).
* A procedure called without its `!`. The `!` is part of the name: `greet!` and `greet`
  are two names.

  ```python
  greet!() =
      print! "hi"
  greet() # NameError: greet is not defined. Do you mean `greet!`?
  ```

* A variable used above the line that defines it. This one says so:

  ```python
  i = 0
  f x =
      y = i + x # NameError: cannot access i before its definition (line 4)
      i = 1
      y + i
  ```

  The `i` of `y = i + x` is the `i` of `f`, defined two lines below, not the outer
  one: a name means one thing in the whole of a scope. A function, on the other hand,
  may call one that is defined further down, since it is not run until it is called:

  ```python
  f() = g()
  g() = 1
  ```

* A variable of another scope. A variable defined inside a block ends with the block.

### AttributeError

The object has no attribute (or method) of that name.

```python
xs = [1, 2, 3]
print! xs.len()
print! "abc".uper()
```

```console
Error[#2078]: File attr1.er, line 2, <module>

2 | print! xs.len()
  :           ---
  :             `- `len` is a function, not a method: write `len(...)`

AttributeError: List(Nat, 3) object has no attribute len

Error[#2078]: File attr1.er, line 3, <module>

3 | print! "abc".uper()
  :              ----
  :                 `- Do you mean `upper`?

AttributeError: Str object has no attribute uper
```

The message names the type the attribute was looked up in, which is the first thing
to check: if it is not the type you expected, the mistake is earlier.

`cannot access attribute foo of an object whose type is not known` is the case of a
parameter with no type: in `f x = x.foo` nothing is known about `x`. Write its type,
`f(x: C) = x.foo`.

A method that changes its object has a `!` in its name (`xs.push! 1`) and exists only
on the mutable type (`xs = ![1, 2]`).

### TypeError

A value of one type is used where another is required. The commonest form:

```python
n: Nat = -1
```

```console
Error[#0040]: File type1.er, line 1, <module>::n

1 | n: Nat = -1
  : ------
  :      |- expected: Nat
  :      `- but found: Int (the value -1)

TypeError: the type of n is mismatched
```

`expected` is what the place requires (the annotation, the parameter); `found` is what
the expression is.

**The number of arguments.** The line under the code is the signature of what is called:

```python
add(a: Int, b: Int) = a + b
print! add(1)
print! add(1, 2, 3)
```

```console
Error[#2999]: File type2.er, line 2, <module>

2 | print! add(1)
  :        ---
  :          `- add: (a: Int, b: Int) -> Int

TypeError: missing 1 argument for add: b (2nd param)

Error[#3186]: File type2.er, line 3, <module>

3 | print! add(1, 2, 3)
  :        ---
  :          `- add: (a: Int, b: Int) -> Int

TypeError: too many arguments for add: it takes 2, but 3 were passed
```

**A branch that is not a block.** `if`, `for!`, `while!` and `match` are not statements
but functions, and what they may or may not run is passed to them as a function, so
that it is evaluated only when it is needed:

```python
x = 1
s = if x == 1, "one", "other"
```

```console
Error[#3270]: File type3.er, line 2, <module>::s

2 | s = if x == 1, "one", "other"
  :                -----
  :                    |- expected: () -> Obj
  :                    |- but found: Str (the value "one")
  :                    `- this argument is a block, passed as a function that takes no argument (it is evaluated only when needed): write `do 1`, or `do:` with the block indented on the next lines

TypeError: the type of if::then (the 2nd argument) is mismatched
```

```python
s = if x == 1, do "one", do "other"
```

**An operator.** An operator is a function with two parameters, `lhs` and `rhs`:

```console
1 | print! 1 + "a"
  :            ---
  :              |- expected: Nat
  :              `- but found: Str (the value "a")

TypeError: the type of `+`::rhs (the 2nd argument) is mismatched
```

### AssignError

A variable that is already defined is defined again.

```python
x = 1
x = 2
```

```console
Error[#2919]: File assign1.er, line 2, <module>

2 | x = 2
  : -
  : `- the value of a variable does not change once it is defined. Use another name, or an object that can be changed later (define `x = !0`, update it with `x.update! n -> n + 1`)

AssignError: variable x cannot be assigned more than once
```

`=` is a definition, not an assignment: it gives a name to a value, once. What changes
is not the variable but the object, if it is a mutable one (`!`):

```python
x = !1
x.update! n -> n + 1
```

### IndexError, KeyError

An index or a key that the compiler can see is not there. These are reported when the
program is compiled, not when it runs, because the type of a literal list holds its
length and the type of a literal dict its keys.

```python
xs = [1, 2, 3]
print! xs[3]
d = {"a": 1}
print! d["b"]
```

```console
IndexError: index 3 is out of range: there are 3 elements, so the indices are 0 to 2

KeyError: the dict has no key "b" (its keys: "a")
```

### HasEffect

A side effect in a place that may not have one: a function, or a method of an immutable
class. Printing, reading input, and changing a mutable object are side effects.

```python
log x =
    print! x
    x
```

```console
Error[#0404]: File eff1.er, line 2, <module>::log

2 |     print! x
  :     --------
  :            `- a function may not cause side effects. If they are intended, make it a procedure by adding `!` to its name (`log! x = ...`); in a block, use `do!` and `=>` in place of `do` and `->`

HasEffect: this expression causes a side-effect
```

```python
log! x =
    print! x
    x
```

A *function* (`f`, `->`, `do`) returns the same value for the same arguments and does
nothing else; a *procedure* (`f!`, `=>`, `do!`) may do anything. A procedure can call a
function, not the reverse, so the `!` spreads to the callers: that is intended, it is
how a reader sees from a name that something happens. See
[side effects](../syntax/07_side_effect.md).

### MoveError

A mutable object is used through a name that has given it away.

```python
v = ![1]
w = v
v.push! 2
```

```console
Error[#0534]: File move1.er, line 3, ::move1.er

3 | v.push! 2
  : -
  : `- a mutable object has one owner: assigning it to another variable or passing it as an argument hands it over, and the old name can no longer be used. Use the new owner, or give away a copy (`v.copy()` for a list, a set or a dict)

MoveError: v was moved in line 2
```

`w = v` does not make a second name for the list: it hands the list over to `w`.
Use `w` from then on, or hand over a copy (`w = v.copy()`). See
[ownership](../syntax/20_ownership.md).

### VisibilityError

An attribute is used from outside the place it is visible in.

```python
C = Class {x = Int}
c = C.new {x = 1}
print! c.x
```

```console
Error[#2248]: File vis1.er, line 3, <module>::C

3 | print! c.x
  :          -
  :          `- define it with a leading `.` (`.x`) to make it accessible from outside; inside the class that defines it, it is `self::x`

VisibilityError: x is a private variable
```

What is defined without a leading `.` is private: `{x = Int}` is a private attribute,
`{.x = Int}` a public one. The same holds for the variables of a module. See
[visibility](../syntax/21_visibility.md).

### ImportError

The module was not found, or importing it failed. For a Python module use `pyimport`.

### CyclicError

A mutable object contains itself, directly or through other objects. Such a cycle
could never be freed.

```python
a as List!(Obj, _) = ![]
a.push! a
```

```console
CyclicError: circular reference detected: a → a
```

### RecursionError

A definition that needs itself in order to be complete.

```python
C = Class D
D = Class C
```

```console
RecursionError: cyclic definition detected: D -> C -> D
```

A type that refers to itself inside a container is fine, since the container can be
empty: `Node = Class {next = Node or NoneType}`.

### InheritanceError

A class inherits from something it cannot: a class that is not `@Inheritable`, or a
trait (a trait is implemented, not inherited).

### NotConstExpr

A place that needs a value known at compile time (a type argument, a constant) was
given one that is not.

### FeatureError

Raised when an experimental feature that is not officially provided is detected.

### CompilerSystemError

Raised when an error occurs inside the compiler. This is a bug of the compiler, not
of your program: please [report it](https://github.com/erg-lang/erg/issues) with the
message.

### Kinds that are defined and not raised

`ErrorKind` has more names than the compiler uses. If you look for one of these, the
case is reported under another:

| Not raised | Reported as |
| --- | --- |
| `PurityError` | `HasEffect` |
| `BorrowError` | `MoveError` |
| `UnboundLocalError` | `NameError` (`cannot access ... before its definition`) |
| `IndentationError`, `TabError`, `PatternError` | `SyntaxError` |

## Warnings

A warning does not stop the compilation.

### UnusedWarning

A variable, or the value of an expression, is never used.

```console
Warning[#0197]: File warn1.er, line 1, <module>

1 | x = 1
  : -

UnusedWarning: x is not used
```

### SyntaxWarning

This happens when syntactically sound but redundant or uncommon code is detected (e.g., unnecessary `()`).

```python
if (True): # SyntaxWarning: unnecessary parentheses
    ...
```

### DeprecationWarning

Raised if the referenced object is deprecated.
(Developers should always provide an alternative Hint when raising this Warning.)

### FutureWarning

Raised when code is detected that may cause problems in the future.
This warning is caused by version compatibility issues (including libraries) or changes in syntax or API.
