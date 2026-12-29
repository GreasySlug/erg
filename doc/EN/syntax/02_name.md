# Variable

Variables are a type of algebra; algebra in Erg - sometimes simply referred to as variable if there is no confusion - refers to the feature to name objects and make them referable from elsewhere in the code.

A variable is defined as follows.
The `n` part is called the variable name (or identifier), `=` is the assignment operator, and the `1` part is the assigned value.

```python
n = 1
```

The `n` defined in this way can thereafter be used as a variable to denote the integer object `1`. This system is called assignment (or binding).
We have just said that `1` is an object. We will discuss what an object is later, but for now we will assume that it is something that can be assigned to, i.e., on the right side of the assignment operator (`=`, etc.).

If you want to specify the "type" of a variable, do the following. The type is roughly the set to which an object belongs, as will be explained later.
Here we specify that `n` is a natural number (`Nat`) type.

```python
n: Nat = 1
```

Note that, unlike other languages, multiple assignments are not allowed.

```python,compile_fail
# NG
l1 = l2 = [1, 2, 3] # SyntaxError: multiple assignment not allowed
```

```python
# OK
l1 = [1, 2, 3]
l2 = l1
```

It is also not possible to reassign to a variable. The syntax that can be used instead, to hold mutable states, are described later.

```python,compile_fail
i = 1
i = i + 1 # AssignError: cannot assign twice
```

The REPL is the one exception: its top level is a single scope for the whole session, so a later input may bind a name again, as in `x = 1` followed by `x = 2`.

You can define a variable with the same name in the inner scope, but you are only covering it over, not destructively rewriting its value. If you go back to the outer scope, the value will return as well.
Note that this is a different behavior than the Python "statement" scope.
This kind of functionality is generally referred to as shadowing. However, unlike shadowing in other languages, you cannot shadow in the same scope.

```python
x = 0
# x = 1 # AssignError: cannot assign twice
if True, do:
    x = 1 # different from outer x with same name
    assert x == 1
assert x == 0
```

The following may seem possible at first glance, but the design of Erg does not allow it. This is a design decision, not a technical constraint.

> __Note__: This check is not implemented yet. Currently the compiler accepts the code, and `x` on the right side is the outer variable.

```python,checker_ignore
x = 0
if True, do:
    x = x + 1 # NameError: cannot define variables refer to variables with the same name
    assert x == 1
assert x == 0
```

Even when shadowing is performed, you can still refer to the outer variable by its "fully qualified name".
A fully qualified name is a form of name that explicitly specifies the namespace to which the variable belongs.

```erg
x = 0
if True, do:
    x = 1
    assert x == 1
    assert module::x == 0

C = Class()
C::
    x = 2
C.
    f() =
        x = 3
        assert C::x == 2
        assert x == 3
C.f()
```

Variables defined directly under a module belong to a special namespace called `module`. So you can refer to it as `module::x` and so on. Private attributes of a class are referred to as `C::x`.

> __Note__: The variables of a function or a block cannot be referred to by a fully qualified name (such as `f::x`) yet.

The special namespace includes `module`, which refers to the module itself, and `global`, which refers to the global namespace.

```erg
print! = None

global::print! "Hello, world!"
```

These namespaces cannot be shadowed. Thus, if you specify ``module::x``, ``global::print!``, etc., it will always point to the same object.

```erg,compile_fail
global = None # ERR, cannot shadow the global namespace
```

## Constants

Constants are also a type of algebra. If you start an identifier with a capital letter, it is treated as a constant. They are called constants because once defined, they do not change.
The `N` part is called the constant name (or identifier). Otherwise, it is the same as a variable.

```python,compile_fail
N = 0
if True, do:
    N = 1 # AssignError: constants cannot be shadowed
    None
```

Constants are immutable beyond the defined scope. They cannot be shadowed. Because of this property, constants can be used in pattern matching. Pattern matching is explained later.

For example, constants are used for mathematical constants, information about external resources, and other immutable values.

It is common practice to use all-caps (style in which all letters are capitalized) for identifiers of objects other than [types](./type/01_type_system.md).

```python
PI = 3.141592653589793
URL = "https://example.com"
CHOICES = ["a", "b", "c"]
```

```python
PI = 3.141592653589793
name(x: Ratio) =
    match x:
        (_: {PI}) -> "π"
        _ -> "other"
assert name(PI) == "π"
assert name(1.0) == "other"
```

The above function returns `π` when `x` is `3.141592653589793`. If `x` is changed to any other number, it returns `other`.
`{PI}` is a type whose only element is `PI` (see [Set](./15_set.md)).

> __Note__: A constant itself as a pattern (`PI -> ...`) is not implemented properly yet: such an arm matches any value.

Some objects cannot be bound as constants. Mutable objects, for example. Mutable objects are objects whose states can be changed, as described in detail later.
This is because of the rule that only constant expressions can be assigned to constants. Constant expressions are also discussed later.

```python
X = 1 # OK
```

```python,compile_fail
X = !1 # TypeError: cannot define Int! object as a constant
```

## Delete a Variable

You can delete a variable by using the `Del` function.

```python
x = 1
y = 2
f a = x + a

assert f(2) == 3
Del x
Del y
```

A deleted variable cannot be used any more.

```python,compile_fail
x = 1
Del x
print! x # NameError: cannot access deleted variable x
```

All other variables that depend on the variable (that is, that refer directly to the value of the variable) are also to be removed.

> __Note__: This is not implemented yet. Currently `f(2)` is a run-time error.

```python,checker_ignore
x = 1
f a = x + a
Del x

f(2) # NameError: f is not defined (deleted in line 3)
```

Note that `Del` can only delete variables defined in the user-defined module. Built-in constants such as `True` cannot be deleted.

```python,compile_fail
Del True # SyntaxError: expected identifier, but found literal
Del print! # NameError: built-in variable print! cannot be deleted
```

## Appendix: Assignment and Equivalence

Note that `x == a` is not necessarily true when `x = a`. An example is NaN of `Float`. This is the formal specification of floating-point numbers as defined by IEEE 754.
For this reason `Float` has no `==` in Erg.

```python
nan = float "nan"
assert not nan.nearly_eq(nan)
assert not(nan <= nan)
```

There are other objects for which no equivalence relation is defined in the first place.

```python,compile_fail
f = (x: Int) -> x**2 + 2x + 1
g = (x: Int) -> (x + 1)**2
f == g # TypeError: cannot compare function objects
```

Classes can be compared, but two classes are different even if they have the same definition.

```python
C = Class {i = Int}
D = Class {i = Int}
assert C != D
```

Strictly speaking, `=` does not assign the right-hand side value directly to the left-hand side identifier.
In the case of function and class objects, "modification" such as giving variable name information to the object is performed. However, this is not the case for structural types.

```python
f x = x
print! f # <function f at 0x...>
g x = x + 1
print! g # <function g at 0x...>

C = Class {i = Int}
print! C # <class '<module>.C'>
```

<p align='center'>
    <a href='./01_literal.md'>Previous</a> | <a href='./03_declaration.md'>Next</a>
</p>
