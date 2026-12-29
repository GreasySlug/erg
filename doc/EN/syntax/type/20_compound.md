
# Compound Type

## Tuple Type

```erg
_: () = ()
_: (Int,) = (1,)
_: (Int, Str) = (1, "a")
_: (Int, Str, Bool) = (1, "a", True)
```

Tuples have a subtype rule for length as well as type inside.
For any Tuple `T`, `U`, the following holds.

* `T <: ()` (unit rule)
* forall N in 0..<Len(U) (Len(U) <= Len(T)), T.N == U.N => T <: U (oblivion rule)

For example, `(Int, Str, Bool) <: (Int, Str)`.

```erg
t = (1, "a", True)
_: (Int, Str) = t
_: () = t
```

However, these rules do not apply to the tuple-like part of a Function type, because this part is not really the tuples.

```erg,compile_fail
add(x: Int, y: Int): Int = x + y
_: (Int,) -> Int = add # TypeError
```

In addition, return values of Unit types can be ignored, but the compiler warns if a return value of another type is ignored.

## List Type

```erg
_: [Int; 0] = []
_: [Int; 2] = [1, 2]
_: [Int; _] = [1, 2] # the length is arbitrary
_: List(Int) = [1, 2] # same as above
```

A similar subtype rule for the length exists for lists as for tuples.

* `[T; M] <: [T; N]` if `M >= N` (oblivion rule)

```erg
l: [Int; 3] = [1, 2, 3]
_: [Int; 2] = l
_: [Int; 0] = l
```

Lists like the one below are not valid types. It is an intentional design to emphasize that the elements of the list are homogenized.

```erg,compile_fail
a: [Int, Str] = [1, "a"] # SyntaxError
```

Because of this, detailed information about each element is lost. To preserve this, refinement types can be used.

```erg
a: {A: [Int or Str; 2] | A[0] == 1} = [1, "a"]
```

```erg,compile_fail
a: {A: [Int or Str; 2] | A[0] == 1} = ["a", 1] # TypeError
```

## Set Type

```erg
_: {Int; 2} = {1, 2}
_: {Int; _} = {1, 2, 3} # the length is arbitrary
```

Set types have length information, but mostly useless. This is because duplicate elements are eliminated in sets, but duplicate elements cannot generally be determined at compile time.
In the first place, the length of the information is not very meaningful in a Set.

`{}` is the empty set. Note that `{X}` is not a set type, but a type that contains only one constant `X`.

## Dict Type

```erg
_: {Str: Int} = {:}
_: {Str: Int} = {"a": 1}
_: {Str: Int, Int: Str} = {"a": 1, 1: "a"}
```

`{X: Y}` is the same as `Dict({X: Y})`. A dict type is a subtype of the one that has the union of its keys and of its values, e.g. `{X: Y, Z: W} <: {X or Z: Y or W}`.

```erg
f(d: {Str: Int, Int: Str}): {Str or Int: Int or Str} = d
```

## Record Type

```erg
_: {=} = {=}
_: {i = Int} = {i = 1}
_: {i = Int; j = Int} = {i = 1; j = 2}
_: {.i = Int; .j = Int} = {.i = 1; .j = 2}
```

A private record type is a super type of a public record type.

e.g. `{.i = Int} <: {i = Int}`

```erg
_: {i = Int} = {.i = 1}
```

## Function Type

```erg
unit(): () = ()
_: () -> () = unit

succ(x: Int): Int = x + 1
_: Int -> Int = succ

longer(n: Int, s: Str): Bool = len(s) > n
_: (Int, Str) -> Bool = longer

# named parameter
add(x: Int, y: Int): Int = x + y
_: (x: Int, y: Int) -> Int = add

# default parameter
add0(x: Int := 0, y: Int := 0): Int = x + y
_: (x := Int, y := Int) -> Int = add0

# variable-length parameter
cat(*objs: Obj): Str = "".join(map(str, objs))
_: (*objs: Obj) -> Str = cat

# quantified parameter
id|T: Type|(x: T): T = x
_: (|T: Type|(x: T) -> T) = id

# quantified parameter with default type
id_or_none x := None = x
_: (|T: Type|(x: T := NoneType) -> T) = id_or_none
```

Parameters that borrow a mutable object are written with `ref`/`ref!`.

```erg
clear!(ref! s: Str!) = s.set! ""
```

## Bound Method Type

A method that is taken out of an object is a function whose receiver is already bound.

```erg
g = 1.__add__
_: Nat -> Nat = g
assert g(2) == 3
```

The type of a method with its receiver type is written `C.(T) -> U`. The type `C.(T) -> U` is a subtype of `T -> U`. They are almost the same, but ``C.(T) -> U`` is the type of a method whose receiver type is `C`, and the receiver is accessible via an attribute `__self__`.

> __Note__: The notation `C.(T) -> U` and `.__self__` are not implemented yet.

```erg,checker_ignore
Int.() -> Int
Int.(other: Int) -> Int
# e.g. 1.__add__: Int.(Int) -> Int
```

<p align='center'>
    <a href='./19_bound.md'>Previous</a> | Next
</p>
