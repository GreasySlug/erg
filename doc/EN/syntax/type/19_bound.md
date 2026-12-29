# Type Bound

Type bounds add conditions to type specifications. A function that realizes this is a guard (guard clause).
This feature is available for the parameters of functions and anonymous functions, as well as refinement types.
A guard is written after the type, separated by `|`.

## Predicate

You can specify the condition that the variable satisfies with an expression (predicate expression) that returns `Bool`.
Only [value objects](./08_value.md), operators and compile-time functions can be used.

```python
# lists of length 6 or greater
f(a: List(Int, N | N > 5)) = sum a
assert f([1, 2, 3, 4, 5, 6]) == 21

g = (n: Int | n >= 1) -> n - 1
assert g(3) == 2

Odd = {I: Int | I % 2 == 1}
_: Odd = 3

Positive = {R: Ratio | R > 0}
R2Plus = (Positive, Positive)
_: R2Plus = (0.5, 1.5)
```

```python,compile_fail
f(a: List(Int, N | N > 5)) = sum a

f [1, 2, 3] # TypeError
```

A bound that involves more than one variable can be written in the type variable list, or in a refinement type over several elements.

> __Note__: This is not implemented yet.

```python,checker_ignore
f|T, N: Nat | N > 5|(a: [T; N]) = ...
R2Plus = {(L, R) | L, R: Ratio; L > 0 and R > 0}
GeneralizedOdd = {I | U; I <: Div(Nat, U); I % 2 == 1}
```

<p align='center'>
    <a href='./18_mut.md'>Previous</a> | <a href='./20_compound.md'>Next</a>
</p>