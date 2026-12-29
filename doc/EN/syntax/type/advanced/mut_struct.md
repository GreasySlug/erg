# Mutable Structure Type

The ``T!`` type is described as a box type that can be replaced by any ``T`` type object.

```python
Particle! = Class {.energy = Int!}
Particle!.
    apply_electric_field!(ref! self, field: Int) =
        self.energy.update! e -> e + field

p = Particle!.new {.energy = !0}
p.apply_electric_field! 3
assert p.energy == 3
```

The ``T!`` type can replace data, but it cannot change its structure.
More like the behavior of a real program, it cannot change its size (on the heap). Such a type is called an immutable structure (mutable) type.

In fact, there are data structures that cannot be represented by invariant structure types.
For example, a mutable-length list. An object whose length is fixed to `N` can be replaced by any `[T; N]`, but cannot be replaced by objects of type `[T; N+1]` and so on.

In other words, the length cannot be changed. To change the length, the structure of the type itself must be changed.

This is achieved by Mutable structure (mutable) types.

```python
v as [Str; 0]! = ![]
v.push! "Hello"
v: [Str; 1]!
```

```python,compile_fail
v as [Str; 0]! = ![]
v.push! "Hello"
_: [Str; 0]! = v # TypeError: expected: List!(Str, 0), but found: List!(Str, 1)
```

For mutable structure types, a method can change a type argument of its receiver. In the above case, the type `[Str; 0]!` is changed to `[Str; 1]!` and so on. That is, the length can be changed.
Incidentally, the `[T; N]!` type is the sugar-coated syntax of the `List!(T, N)` type.

Mutable structure types can of course be user-defined. The change of the type argument is specified with `~>`.

> __Note__: `~>` is not implemented yet for user-defined types.

```python,checker_ignore
# This method moves the State from "base" to "excited".
Particle!|State: {"base", "excited"}| = Class {.energy = Int!}
Particle!.
    apply_electric_field!(ref! self("base" ~> "excited"), field: Int) = ...

Stack!|T, N: Nat| = Class {.items = [T; N]!}
Stack!(T, N).
    push!(ref! self(N ~> N+1), x: T) = self.items.push! x
```
