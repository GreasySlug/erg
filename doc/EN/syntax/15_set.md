# Set

A set represents a collection, which is structurally a duplicate, unordered array.

```python
assert set([1, 2, 3, 2, 1]) == {1, 2, 3}
assert {1, 2} == {1, 1, 2} # duplicates are automatically removed
assert {1, 2} == {2, 1}
```

Sets can be declared by specifying type and length.

```python
a: {Int; 3} = {0, 1, 2} # OK
```

```python,compile_fail
b: {Int; 3} = {0, 0, 0} # NG, Duplicates are deleted, and the length changes.
# TypeError: the type of b is mismatched
# expected:  Set(Int, 3)
# but found: Set({0}, 1)
```

In addition, only objects that implement the `Eq` and `Hash` traits can be elements of the Set.

Therefore, it is not possible to use the Set elements such as a Float.

```python,compile_fail
d = {0.0f64, 1.0f64} # NG
# TypeError: the type of _ is mismatched
# expected:  Eq and Hash
# but found: Float
```

Sets can perform set operations.

```python
assert 1 in {1, 2, 3}
assert not(1 in {})
assert {1}.union({2}) == {1, 2}
assert {1, 2}.intersection({2, 3}) == {2}
assert {1, 2}.difference({2}) == {1}
```

A set is a homogeneous collection. Objects of different classes cannot coexist as they are.

```python,compile_fail
s = {"a", 1, "b", -1} # SyntaxError: all elements of a set must be of the same type
```

> __Note__: Homogenizing them with a type specification such as `{Int or Str; 4}` is not implemented yet.

## Sets as types

Sets can also be treated as types. Such types are called __Enum types__.

```python
i: {1, 2, 3} = 1
assert i in {1, 2, 3}
```

Elements of the set are directly elements of the type.
Note that the sets themselves are different.

```python
mut_set = !{1, 2, 3}
mut_set.add! 4
assert mut_set == {1, 2, 3, 4}
```

<p align='center'>
    <a href='./14_record.md'>Previous</a> | <a href='./16_type.md'>Next</a>
</p>
