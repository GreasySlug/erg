# Function type with keyword arguments

```python
h|T: Type|(f: (y: Int, x: Int) -> T): T = f(y := 1, x := 2)

sub(x: Int, y: Int): Int = x - y
assert h(sub) == 1
```

The subtyping rules for functions with keyword arguments are as follows.

* `((x: T, y: U) -> V) <: ((T, U) -> V)`, where x, y are arbitrary keyword parameters
* `((y: U, x: T) -> V) <: ((x: T, y: U) -> V)`
* `((x: T, y: U) -> V) <: ((y: U, x: T) -> V)`

This means that keyword arguments can be deleted or replaced.

```python
f(x: Int, y: Str): Bool = len(y) > x

_: (Int, Str) -> Bool = f
_: (x: Int, y: Str) -> Bool = f
```

> __Note__: The replacement of keyword arguments of different types is not implemented yet.

```python,checker_ignore
f(x: Int, y: Str): Bool = len(y) > x

_: (y: Str, x: Int) -> Bool = f
```

But you can't do both at the same time.
That is, you cannot cast `(x: T, y: U) -> V` to `(U, T) -> V`.

```python,compile_fail
f(x: Int, y: Str): Bool = len(y) > x

_: (Str, Int) -> Bool = f # TypeError
```

Note that keyword arguments are attached only to top-level tuples, and not to lists or nested tuples.

```python
f(x: Int, ys: (Int,)): Int = x + ys[0]
_: (x: Int, ys: (Int,)) -> Int = f
```

```python,compile_fail
f: (x: Int, ys: (y: Int,)) -> Int # SyntaxError: invalid type specification
f(x, ys) = x + ys[0]
```