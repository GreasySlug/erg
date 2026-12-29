# Quantified Dependent Type

Erg has quantified and dependent types. Then naturally, it is possible to create a type that combines the two. That is the quantified dependent type.

```python
# same as {S: Str | len(S) != 0}
f(s: Str | len(s) != 0) = s
# same as {A: [Int; _] | len(A) > 0}
g(l: List(Int, N | N > 0)) = sum l

assert f("a") == "a"
assert g([1, 2]) == 3
```

```python,compile_fail
g(l: List(Int, N | N > 0)) = sum l

g [] # TypeError
```

The standard form of quantified dependent types is `K(A, ... | Pred)`. ``K`` is a type constructor, `A, B` are type arguments, and `Pred` is a conditional expression.

Quantified dependent types as left-hand side values can only define methods in the same module as the original type.

> __Note__: This is not implemented yet. A particular value can be given as a type argument.

```python,checker_ignore
K|A: Nat| = Class ...
K(A | A >= 1).
    method! ref! self(A ~> A+1) = ...
```

```python
K|A: Nat| = Class {.value = Int}
K(1).
    method self = self.value

k: K(1) = K.new {.value = 3}
assert k.method() == 3
```

Quantified dependent types as right-hand side values can be used to specify the type of a variable, too. `N` is declared by its use in the condition.

```python
a: List(Int, N | N > 1) = [1, 2]
```

```python,compile_fail
a: List(Int, N | N > 1) = [1] # TypeError
```
