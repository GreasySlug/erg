# Subtyping

In Erg, class inclusion can be determined with the comparison operators `<`, `>`.

```python
assert Nat < Int
assert Int < Obj
assert {1, 2} > {1}
assert {=} > {x = Int}

# 1..10 <: Nat
f(x: 1..10): Nat = x
# {I: Int | I >= 1} <: {I: Int | I >= 0}
g(x: {I: Int | I >= 1}): {I: Int | I >= 0} = x
```

Note that this has a different meaning than the `<:` operator. `<:` declares that the type on the left-hand side is a subtype of the type on the right-hand side, and is meaningful only at compile-time.

```python
add|T <: Add(T)|(l: T, r: T) = l + r
assert add(1, 2) == 3

assert Nat < Int
```

You can also specify `Self <: Add` for a polymorphic subtype specification, for example ``Self(R, O) <: Add(R, O)``.

## Structural types and class type relationships

Structural types are types for structural typing and are considered to be the same object if they have the same structure.

```python
T = Structural {i = Int}
U = Structural {i = Int}

assert T == U
t: T = {i = 1}
assert t in T
assert t in U
```

In contrast, classes are types for nominal typing. Two classes are different even if they have the same structure.

```python
C = Class {i = Int}
D = Class {i = Int}

assert C != D
c = C.new {i = 1}
assert c in C
assert c notin D
```

## Subtyping of subroutines

Arguments of subroutines can be specified with a trait as well as with a class.
Then each argument may be an object of a different class that implements the trait.

```python
Showable = Trait {.show = (self: Self) -> Str}
IntShow = Patch Int, Impl := Showable
IntShow.
    show self = str self
StrShow = Patch Str, Impl := Showable
StrShow.
    show self = self

show_both(x: Showable, y: Showable): Str = x.show() + y.show()
assert show_both(1, "a") == "1a"
```

This is not enough for a binary operation such as `+`, because nothing tells that the two arguments can be added to each other.
It must be specified as "a single class that is a subtype of that type" using the partial type specification.

```python
# OK
f1(x: Int, y: Int) = x + y
# OK
# A is some concrete class
f3|A <: Add(A)|(x: A, y: A) = x + y
```

```python,compile_fail
# NG
f2(x: Add(Int), y: Add(Int)) = x + y # TypeError: Add(Int) is not known to be addable to Add(Int)
```

Type inference in subroutines also follows this rule. When a variable in a subroutine has an unspecified type, the compiler first checks to see if it is an instance of one of the classes, and if not, looks for a match in the scope of the trait. If it still cannot find one, a compile error occurs. This error can be resolved by using a structural type, but since inferring an anonymous type may have unintended consequences for the programmer, it is designed to be explicitly specified by the programmer with `Structural`.

## Class upcasting

```python
i: 1..5 = 1
i as (Int or Str)
i as (1..10)
i as {I: Int | I >= 0}
```

<p align='center'>
    <a href='./15_quantified.md'>Previous</a> | <a href='./17_type_casting.md'>Next</a>
</p>