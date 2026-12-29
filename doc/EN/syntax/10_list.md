# List

A list is the most basic __collection (aggregate)__.
A collection is an object that can hold multiple objects inside it.

```python
a = [1, 2, 3]
a: [Int; 3] # Type specification: number after semicolon is the number of elements
# Use `_` if the number of elements is not known
a: [Int; _]

mut_a = [!1, !2, !3]
mut_a[0].inc!()
assert mut_a == [2, 2, 3]
```

As a rule, lists cannot contain objects of different types.

```python,compile_fail
[1, "a"] # TypeError: 1st element is Int, but 2nd element is Str
```

However, you can bypass the restriction by explicitly specifying the type like this.

```python
a: [Int or Str; 2] = [1, "a"]
```

## Slice

A list can also have multiple values taken out at once. This is called slicing.

```python
l = [1, 2, 3, 4]
# Same as l[1:3] in Python
assert l[1..<3] == [2, 3]
assert l[1..2] == [2, 3]
# Same as l[1:2] in Python
assert l[1..1] == [2]
# Same as l[::2] in Python
assert l[slice(None, None, 2)] == [1, 3]
```

The object obtained by slicing is an (immutable) copy to a list.

```python
l = ![1, 2, 3, 4]
s = l[1..2]
l.update_nth! 1, _ -> 0
assert l == [1, 0, 3, 4]
assert s == [2, 3]
s: [Nat; _]
```

<p align='center'>
    <a href='./09_builtin_procs.md'>Previous</a> | <a href='./11_dict.md'>Next</a>
</p>
