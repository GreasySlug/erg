# Subroutine Signatures

## Func

```python,checker_ignore
some_func(x: T, y: U) -> V
some_func: (T, U) -> V
```

## Proc

```python,checker_ignore
some_proc!(x: T, y: U) => V
some_proc!: (T, U) => V
```

## Func Method

The method type cannot be specified externally with ``Self``.

```python,checker_ignore
.some_method(self, x: T, y: U) => ()
# Self.(T, U) => () takes ownership of self
.some_method: (Ref(Self), T, U) => ()
```

## Proc Method (dependent)

In the following, assume that the type `T!` takes the type argument `N: Nat`. To specify it externally, use a type variable.

```python,checker_ignore
K!: Nat -> Type
# ~> indicates the state of the type argument before and after application (in this case, self must be a variable reference)
K!(N).some_method!: (Ref!(K! N ~> N+X), X: Nat) => ()
```

As a note, the type of `.some_method` is `|N, X: Nat| (Ref!(K! N ~> N+X), {X}) => ()`.
For methods that do not have `ref!`, i.e., are deprived of ownership after application, the type argument transition (`~>`) cannot be used.

If ownership is taken, it is as follows.

```python,checker_ignore
# If you don't use N, you can omit it with _.
# .some_method!: |N, X: Nat| (T!(N), {X}) => T!(N+X)
.some_method!|N, X: Nat|(self: T!(N), X: Nat) => T!(N+X)
```

## Operator

An operator is a subroutine, too. It can be called as a normal function by enclosing its name with ``.
A binary operator has a `_` on both sides (`_+_`), and a unary one on the side of the operand (`-_`).

```python
assert `_+_`(1, 2) == 3
```

It can be defined as a method, by implementing the trait of the operator.

```python
Foo = Class {.a = Int}
Foo|<: Add(Foo)|.
    Output = Foo
    `_+_` self, other: Foo = Foo.new {.a = self.a + other.a}
Foo|<: Neg|.
    Output = Foo
    `-_` self = Foo.new {.a = -self.a}

x = Foo.new {.a = 1}
y = x + x
assert y.a == 2
z = -y
assert z.a == -2
```

The alphabetic operators such as `and` and `or` cannot be defined by the user.

```python,compile_fail
`and`(x, y, z) = x and y and z # SyntaxError: `and` does not exist or cannot be defined by user
```

<p align='center'>
    <a href='./23_lambda.md'>Previous</a> | <a href='./25_closure.md'>Next</a>
</p>
