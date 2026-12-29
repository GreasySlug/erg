# Spread assignment

In a decomposing assignment, putting `*` in front of a variable expands all remaining elements into that variable. This is called expansion assignment.

```python
[x, *y] = [1, 2, 3]
assert x == 1
assert y == [2, 3]
a, *b = (1, 2, 3)
assert a == 1
# the remaining elements are a list, also if the original is a tuple
assert b == [2, 3]
```

## Extract assignment

Extraction assignment is a convenient syntax for localizing specific attributes within a module or record.

```python
{sin; cos; tan} = import "math"
```

After that, you can use `sin, cos, tan` locally.

You can do the same with records.

```python
record = {.x = 1; .y = 2}
{x; y} = record
assert x == 1 and y == 2
```

If you want to expand all, use `{*} = record`. It is `open` in OCaml.

> __Note__: This is not implemented yet.

```python,checker_ignore
record = {.x = 1; .y = 2}
{*} = record
assert x == 1 and y == 2
```

<p align='center'>
    <a href='./29_comprehension.md'>Previous</a> | <a href='./31_decorator.md'>Next</a>
</p>
