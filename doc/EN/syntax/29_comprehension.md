# Comprehension

You can create an List with `[(expr |)? (name <- iterable;)+ (| predicate)?]`,
a set with `{(expr |)? (name <- iterable;)+ (| predicate)?}`,
a Dict with `{(key: value |)? (name <- iterable;)+ (| predicate)?}`.

The first part of the clauses separated by `|` is called the layout clause, the second part is called the binding clause, and the third part is called the guard clause.
Either a guard clause or a layout clause can be omitted, but bind clauses cannot be omitted, and a guard clause cannot precede a bind clause.

Comprehension example

```python
# layout clause: i
# bind clause: i <- [0, 1, 2]
assert [i | i <- [0, 1, 2]] == [0, 1, 2]

# If you only want to filter, you can omit the layout clause
# This is same as [0, 1, 2].iter().filter(i -> i % 2 == 0).to_list()
assert [i <- [0, 1, 2] | i % 2 == 0] == [0, 2]

# layout clause: i / 2
# bind clause: i <- 0..2
assert [i/2 | i <- 0..2] == [0.0, 0.5, 1.0]

# layout clause: (i, j)
# bind clause: i <- 0..2, j <- 0..2
# guard clause: (i + j) % 2 == 0
assert [(i, j) | i <- 0..2; j <- 0..2 | (i + j) % 2 == 0] == [(0, 0), (0, 2), (1, 1), (2, 0), (2, 2)]

assert {i % 2 | i <- 0..9} == {0, 1}
# A later value overwrites the former one of the same key
assert {k: v | k <- ["a", "b"]; v <- [1, 2]} == {"a": 2, "b": 2}
```

## Refinement type

Similar to comprehensions are refinement types. A refinement type is a type (enumerated type) created in the form `{Name: Type | Predicate}`.
In the case of the refinement type, only one Name can be specified and the layout cannot be specified, and the Predicate can be calculated at compile time, that is, only a constant expression can be specified.

```python
Natural = {I: Int | I >= 0}
Digit = {I: Int | I >= 0 and I <= 9}

i: Natural = 10
j: Digit = 9
```

```python,compile_fail
Digit = {I: Int | I >= 0 and I <= 9}

i: Digit = 10 # TypeError: the type of i is mismatched
```

Multiple values can be handled if it is a tuple type. If the predicate expression is only `and`, it can be replaced with `;`.

> __Note__: These are not implemented yet.

```python,checker_ignore
Nat2D = {(I, J): (Int, Int) | I >= 0 and J >= 0}
# or
Nat2D = {(I, J): (Int, Int) | I >= 0; J >= 0}
```

<p align='center'>
    <a href='./28_pattern_matching.md'>Previous</a> | <a href='./30_spread_syntax.md'>Next</a>
</p>
