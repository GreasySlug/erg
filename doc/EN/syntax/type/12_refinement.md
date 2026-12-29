# Refinement Type

Refinement type is a type constrained by a predicate expression. Enumeration types and interval types are syntax sugar of refinement types.

The standard form of a refinement type is `{Elem: Type | (Pred)*}`. This means that the type is a type whose elements are `Elem` satisfying `Pred`.
The type that can be used for the refinement type is [Value type](./08_value.md) only.

```python
Natural = {N: Int | N >= 0} # same as `Nat` and `0.._`
Odd = {N: Int | N % 2 == 1}
Char = {S: Str | len(S) == 1}
List3OrMore = {A: [Int; _] | len(A) >= 3}

_: Natural = 0
_: Odd = 3
_: Char = "a"
_: List3OrMore = [1, 2, 3, 4]
```

When there are multiple preds, they can be separated by `;` or `and` or `or`. `;` and `and` mean the same thing.

The elements of `Odd` are `1, 3, 5, 7, 9, ...`.
It is called a refinement type because it is a type whose elements are part of an existing type as if it were a refinement.

The `Pred` is called a predicate expression. It is checked by running it: whenever a value
is checked against the type, the refinement variable is bound to that value and the predicate
is evaluated at compile time. Arithmetic and calls of compile-time functions may therefore
appear in it.

```python
Root = {X: Int | X**2 - 5 * X + 6 == 0} # 2 and 3 are of this type, 5 is not
_: Root = 2
IsOdd(N: Int): Bool = N % 2 == 1
_: {N: Int | IsOdd(N)} = 7
```

```python,compile_fail
Root = {X: Int | X**2 - 5 * X + 6 == 0}
_: Root = 5 # TypeError
```

What the compiler does not do is *solve* the predicate: it cannot tell you that the type
above is `{2, 3}`, only whether a value you hand it belongs.

## Subtyping rules for refinement types

All refinement types are subtypes of the type specified in the `Type` part.

```python
f(i: {I: Int | I <= 0}): Int = i # {I: Int | I <= 0} <: Int
```

Otherwise, the current Erg has a subtyping type rule for integer comparisons.

```python
# {I: Int | I <= 0} <: {I: Int | I <= 5}
f(i: {I: Int | I <= 0}): {I: Int | I <= 5} = i
```

```python,compile_fail
# the reverse does not hold
f(i: {I: Int | I <= 5}): {I: Int | I <= 0} = i # TypeError
```

## Smart Cast

It's nice that you defined `Odd`, but as it is, it doesn't look like it can be used much outside of literals. An `Int` object of which nothing more is known cannot be used as an `Odd`.
For enumerated and interval types, testing the object with `in` is enough to promote it, i.e., to downcast an `Int`.

```python
Digit = 0..9

to_char(d: Digit): Str = str d

show(i: Int): Str =
    if i in Digit:
        do: to_char i # i: Digit
        do: "?"

assert show(7) == "7"
assert show(10) == "?"
```

They can also be used as a type specification in `match`.

```python
size(i: Int): Str =
    match i:
        (_: 0..9) -> "one digit"
        (_: Nat) -> "more digits"
        _ -> "negative"

assert size(5) == "one digit"
assert size(50) == "more digits"
assert size(-5) == "negative"
```

A class made from a refinement type accepts only values that satisfy the predicate.

```python
OddInt = Class {N: Int | N % 2 == 1}
o = OddInt.new 3
```

```python,compile_fail
OddInt = Class {N: Int | N % 2 == 1}
o = OddInt.new 4 # TypeError
```

Besides `.new`, there is to be an auxiliary constructor called `.try_new` that tests the value at run time and returns a `Result` type.

> __Note__: `.try_new` is not implemented yet. Nor is a predicate such as that of `Odd` tested at run time, so do not use such a type with `in` or in a `match`.

```python,checker_ignore
Odd = {N: Int | N % 2 == 1}
i = Odd.try_new 4 # i: Result Odd
```

However, Erg cannot currently make sub-decisions such as `Even` because it was not `Odd`, etc.

## Enumerated, Interval and Refinement Types

The enumerative/interval types introduced before are syntax sugar of the refinement type.
`{a, b, ...}` is `{I: Typeof(a) | I == a or I == b or ... }`, and `a..b` is desugarized to `{I: Typeof(a) | I >= a and I <= b}`.

```python
# {1, 2} == {I: Int | I == 1 or I == 2}
f1(i: {1, 2}): {I: Int | I == 1 or I == 2} = i
g1(i: {I: Int | I == 1 or I == 2}): {1, 2} = i
# 1..10 == {I: Int | I >= 1 and I <= 10}
f2(i: 1..10): {I: Int | I >= 1 and I <= 10} = i
g2(i: {I: Int | I >= 1 and I <= 10}): 1..10 = i
# 1..<10 == {I: Int | I >= 1 and I < 10}
f3(i: 1..<10): {I: Int | I >= 1 and I < 10} = i
```

## Refinement pattern

Just as `_: {X}` can be rewritten as `X` (constant pattern), `_: {X: T | Pred}` can be rewritten as `X: T | Pred`.

```python
# this function accepts only lists of length 3 or greater
total(l: List(Int, N | N >= 3)) = sum l
at_least_3(n: Int | n >= 3) = n

assert total([1, 2, 3, 4]) == 10
assert at_least_3(5) == 5
```

```python,compile_fail
total(l: List(Int, N | N >= 3)) = sum l
total [1, 2] # TypeError
```

<p align='center'>
    <a href='./11_enum.md'>Previous</a> | <a href='./13_algebraic.md'>Next</a>
</p>
