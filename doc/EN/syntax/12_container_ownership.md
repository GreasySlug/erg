# Subscript (index access)

`[]` is different from normal methods.

```python
a = [!1, !2]
a[0].inc!()
assert a == [2, 2]
```

Recall that the return value of a subroutine cannot be a reference.
The type of `a[0]` here should clearly be `Ref!(Int!)` (the type of `a[0]` depends on the context).
So `[]` is actually part of a special syntax, just like `.`. Unlike Python, it cannot be overloaded.
It is also not possible to reproduce the behavior of `[]` in a method.

```python
C! = Class {i = Int!}
C!.
    steal!(self) = self::i

# OK (assigning)
c = C!.new({i = !1})
i = c.steal!()
i.inc!()
assert i == 2
# also OK
C!.new({i = !1}).steal!().inc!()
```

A function cannot return a mutable attribute, since it cannot access it without `ref`.

```python,compile_fail
C! = Class {i = Int!}
C!.
    steal(self) = self::i # EffectError: cannot access a mutable object in a function
```

A method that only borrows `self` does not own `self::i` and must not give it away.

> __Note__: This is not checked yet.

```python,checker_ignore
C! = Class {i = Int!}
C!.
    get(ref self): Int! =
        self::i # TypeError: `self::i` is `Int!` (require ownership) but `get` doesn't own `self`
```

Also, `[]` can move an element out of the container, but the other elements are not shifted.

> __Note__: This move is not checked yet. Currently `a[0]` and `i` refer to the same object.

```python,checker_ignore
a = [!1, !2]
i = a[0]
i.inc!()
assert a[1] == 2
a[0] # OwnershipError: `a[0]` is moved to `i`
```

<p align='center'>
    <a href='./11_dict.md'>Previous</a> | <a href='./13_tuple.md'>Next</a>
</p>
