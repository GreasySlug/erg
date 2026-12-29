# Type Narrowing

Erg allows type narrowing by conditional branching.

```python,compile_fail
f(x: Int or NoneType) =
    x + 1 # TypeError
```

The type of `x` is `Int or NoneType`. Because it may be `None`, ``x + 1`` will cause a type error.

```python
f(x: Int or NoneType) =
    if x != None, do:
        x + 1 # OK
```

However, by checking the conditional branch to make sure that `x` is not `None`, as above, the type of `x` is narrowed down to `Int`.
The `isinstance` function does the same thing.

```python
f(x: Int or NoneType) =
    if isinstance(x, Int), do:
        x + 1 # OK
```

## Subroutines and operators that cause the narrowing effect

Currently, only the following subroutines and operators can cause the narrowing effect.

### `in`

The expression `x in T` determines if `x` is an instance of `T`.

```python
f(x: Int or Str) =
    if x in Int, do:
        x + 1 # OK
```

### `notin`

Has the opposite meaning of `in`.

### `isinstance`

Similar to `x in T`, but only if the type is a simple class.

```python
f(x: Int or Str) =
    if x in 1..10, do: # OK
        x + 1
g(x: Int or Str) =
    if isinstance(x, Int), do: # OK
        x + 1
assert f(3) == 4
assert g(3) == 4
```

`isinstance(x, 1..10)` is a run-time error.

### `==`/`is!`

The expressions `x == y` or `x is! y` determine whether `x` is equal to `y` (see the API documentation for the difference between the two).

### `!=`/`isnot!`

The opposite of `==`/`is!`.

### `>=`/`>`/`<=`/`<`

Refinement type methods may be used.

```python
f(i: Int): Nat =
    if i >= 0:
        do i # OK, i is a Nat
        do 0
assert f(3) == 3
assert f(-3) == 0
```

## Subroutines that consume the narrowing effect

`if/if!/while!` causes narrowing only within the block passed as argument.
If you exit the scope, the refinement is removed.
For `assert`, narrowing occurs only within the block after the `assert` call.

### `if`/`if!`

```python
f(x: Int or Str) =
    if x in Int, do:
        x + 1 # OK
```

### `while!`

> __Note__: The narrowing by `while!` is not implemented yet. Use `if!` in the block.

```python,checker_ignore
f!(x: Int! or NoneType) =
    while! do! x != None, do!:
        x.inc!() # OK
```

### `assert`

```python
f(x: Int or NoneType) =
    assert x != None
    y: Int = x
    y
assert f(1) == 1
```

<p align='center'>
    <a href='./16_type.md'>Previous</a> | <a href='./18_iterator.md'>Next</a>
</p>
