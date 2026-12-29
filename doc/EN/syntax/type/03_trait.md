# Trait

Traits are nominal types that add a type attribute requirement to record types.
It is similar to the Abstract Base Class (ABC) in Python, but it has the feature of being able to perform algebraic operations.

Traits are used when you want to identify different classes. Examples of builtin traits are `Eq` and `Add`.
`Eq` requires `==` to be implemented. `Add` requires the implementation of `+` (in-place).

So any class that implements these can be (partially) identified as a subtype of trait.

As an example, let's define a `Norm` trait that computes the norm (length) of a vector.

```python
Norm = Trait {.norm = (self: Self) -> Ratio}
```

Note that traits can only be declared, not implemented.
Traits can be "implemented" for a class as follows:

```python
Norm = Trait {.norm = (self: Self) -> Ratio}

Point2D = Class {.x = Int; .y = Int}
Point2D|<: Norm|.
    norm self = self.x**2 + self.y**2

Point3D = Class {.x = Int; .y = Int; .z = Int}
Point3D|<: Norm|.
    norm self = self.x**2 + self.y**2 + self.z**2

norm x: Norm = x.norm()

assert norm(Point2D.new({.x = 1; .y = 2})) == 5
assert norm(Point3D.new({.x = 1; .y = 2; .z = 3})) == 14
```

Since `Point2D` and `Point3D` implement `Norm`, they can be identified as types with the `.norm` method.

Error if the required attributes are not implemented.

```python,compile_fail
Norm = Trait {.norm = (self: Self) -> Ratio}

Point3D = Class {.x = Int; .y = Int; .z = Int}
Point3D|<: Norm|.
    foo self = 1 # TypeError: norm of Norm is not implemented in Point3D
```

One of the nice things about traits is that you can define methods on them in Patch (described later).

```python
Equal = Trait {.eq = (self: Self, other: Self) -> Bool}

NotEqual = Patch Equal
NotEqual.
    ne self, other = not self.eq(other)

C = Class {.i = Int}
C|<: Equal|.
    eq self, other: C = self.i == other.i

assert C.new({.i = 1}).ne(C.new({.i = 2}))
```

With the `NotEqual` patch, all classes that implement `Equal` will automatically implement `.ne`.
The builtin trait `Eq` works in the same way: a class that implements `==` can also be compared with `!=`.

## Trait operations

Traits, like structural types, can apply operations such as composition, substitution, and elimination (e.g. `T and U`). The resulting trait is called an instant trait.

```python
T = Trait {.f = (self: Self) -> Int}
U = Trait {.g = (self: Self) -> Int}
TU = T and U

C = Class {.x = Int}
C|<: T|.
    f self = self.x
C|<: U|.
    g self = self.x + 1

sum_fg x: TU = x.f() + x.g()
assert sum_fg(C.new {.x = 1}) == 3
```

> __Note__: Elimination, substitution and the comparison of the structures of traits are not implemented yet.

```python,checker_ignore
T = Trait {.x = Int}
U = Trait {.y = Int}
V = Trait {.x = Int; .y = Int}
assert Structural(T and U) == Structural V
assert Structural(V and not U) == Structural T
W = Trait {.x = Ratio}
assert Structural(W) != Structural(T)
assert Structural(W) == Structural(T.replace {.x = Ratio})
```

Trait is also a type, so it can be used for normal type specification.

```python
Norm = Trait {.norm = (self: Self) -> Ratio}

Point2D = Class {.x = Int; .y = Int}
Point2D|<: Norm|.
    norm self = self.x**2 + self.y**2

points: [Norm; 2] = [Point2D.new({.x = 1; .y = 2}), Point2D.new({.x = 3; .y = 4})]
assert points.iter().map(x -> x.norm()).to_list() == [5, 25]
```

## Trait inclusion

`Subsume` allows you to define a trait that contains a certain trait as a supertype. This is called the __subsumption__ of a trait.
In the example below, `FG` subsumes `F` and `G`.
This corresponds to Inheritance in a class, but unlike Inheritance, multiple base types can be combined using `and`.

```python
F = Trait {.f = (self: Self) -> Int}
G = Trait {.g = (self: Self) -> Int}
FG = Subsume F and G

C = Class {.x = Int}
C|<: FG|.
    f self = self.x
    g self = self.x + 1

# `C` implements `FG`, so it implements `F`, too
call_f x: F = x.f()
assert call_f(C.new {.x = 1}) == 1
```

Traits that are partially excluded by `not` are also allowed.

> __Note__: The exclusion is not implemented yet.

## Structural Traits

Traits can be structured. This way, there is no need to explicitly declare the implementation, this is a feature that is called duck typing in Python.

```python
SName = Structural Trait {
    .name = (self: Self) -> Str
}

greet x: SName = "Hello, " + x.name()

C = Class {i = Int}
C.
    # this is an __implicit__ implementation of SName
    name self = "C\{self::i}"

assert greet(C.new {i = 1}) == "Hello, C1"
```

Regular trait, i.e. nominal traits cannot be used simply by implementing a request method, but must be explicitly declared to have been implemented.
In the following example, `greet` cannot be used with an argument of type `C` because there is no explicit declaration of implementation. It must be `C|<: Name|.` instead of `C.`.

```python,compile_fail
Name = Trait {
    .name = (self: Self) -> Str
}

greet x: Name = "Hello, " + x.name()

C = Class {i = Int}
C.
    name self = "C\{self::i}"

greet C.new({i = 1}) # TypeError: the type of greet::x (the 1st argument) is mismatched
```

Structural traits do not need to be declared for this implementation, but instead type inference does not work. Type specification is required for use.

## Polymorphic Traits

Traits can take parameters. This is the same as for polymorphic types.

```python
Mapper T = Trait {
    .MapIter = Type;
    .map = (self: Self, f: T -> Obj) -> .MapIter
}

assert [1, 2, 3].iter().map(x -> "\{x}").to_list() == ["1", "2", "3"]
```

`Mapper` is a trait like the one behind the `.map` method of the builtin iterators.

## Override in Trait

Derived traits can override the type definitions of the base trait.
In this case, the type of the overriding method must be a subtype of the base method type.

```python
# `(self: Self, other: Int) -> Int` is a subtype of `(self: Self, other: Int) -> Int or NoneType`
MyDiv = Trait {
    .div = (self: Self, other: Int) -> Int or NoneType
}
SafeDiv = Subsume MyDiv, Additional := {
    .div = (self: Self, other: Int) -> Int
}
```

## Implementing and resolving duplicate traits in the API

The definitions of `Add`, `Sub`, and `Mul` look like this.

```python
MyAdd R = Trait {
    .Output = Type;
    .`_+_` = (self: Self, other: R) -> .Output
}
MySub R = Trait {
    .Output = Type;
    .`_-_` = (self: Self, other: R) -> .Output
}
MyMul R = Trait {
    .Output = Type;
    .`*` = (self: Self, other: R) -> .Output
}
```

`.Output` is duplicated. If you want to implement these multiple traits at the same time, specify the following.

```python
P = Class {.x = Int; .y = Int}
# P|Self <: Add(P)| can be abbreviated to P|<: Add(P)|
P|Self <: Add(P)|.
    Output = P
    `_+_` self, other: P = P.new {.x = self.x + other.x; .y = self.y + other.y}
P|Self <: Mul(Int)|.
    Output = P
    `*` self, other: Int = P.new {.x = self.x * other; .y = self.y * other}

p = P.new {.x = 1; .y = 2}
q = p + p
r = p * 3
assert q.x == 2
assert r.y == 6
```

Duplicate APIs implemented in this way are almost always type inferred when used, but can also be resolved by explicitly specifying the type with `||`.

> __Note__: This is not implemented yet.

```python,checker_ignore
print! P.Output # TypeError: ambiguous type
print! P|<: Mul(Int)|.Output # <class 'P'>
```

## Appendix: Differences from Rust traits

Erg's trait is faithful to the one proposed by [Schärli et al.](https://www.ptidej.net/courses/ift6251/fall06/presentations/061122/061122.doc.pdf).
In order to allow algebraic operations, traits are designed to be unable to have method implementations directory, but can be patched if necessary.

<p align='center'>
    <a href='./02_basic.md'>Previous</a> | <a href='./04_class.md'>Next</a>
</p>
