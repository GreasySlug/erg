# Tuple

Tuples are similar to arrays, but can hold objects of different types.
Such a collection is called an unequal collection. In contrast, homogeneous collections include arrays, sets, etc.

```python
t = (1, True, "a")
(i, b, s) = t
assert(i == 1 and b == True and s == "a")
```

The tuple `t` can retrieve the nth element in the form `t.n`. You can also write `t[n]` like Python.
Accessing tuple elements is more like an attribute (the existence of the element is checked at compile time, and the type can change depending on `n`) than a method (an array's `[]` is a method).

```python
t = (1, True, "a")
assert t.0 == 1
assert t.1 == True
assert t.2 == "a"
assert t[2] == "a"
```

```python,compile_fail
t = (1, True, "a")
t[3] # IndexError: index 3 is out of range
```

Parentheses `()` are optional when not nested.

```python
t = 1, True, "a"
i, b, s = t
```

Tuples are ordered by their first elements that differ. The elements at the same position must all be comparable, otherwise it is an error. The lengths may differ.

```python
assert((1, 2) < (1, 3))
assert((1, "b") < (2, "a"))
assert((1, 2) < (1, 2, 3))
```

```python,compile_fail
(1, 2) < (1, "a") # TypeError: the 2nd elements of the tuples cannot be compared: Nat and Str
```

Tuples can hold objects of different types, so they do not have the iteration methods of arrays.

```python,compile_fail
t: ({1}, {2}, {3}) = (1, 2, 3)
t.iter().map(x -> x + 1) # TypeError: `.iter` is a method of List, not of Tuple({1}, {2}, {3})
```

If all types are the same, they can be represented by `(T; n)` like arrays, but this still does not allow the methods above.

> __Note__: The notation `(T; n)` is not implemented yet.

```python,checker_ignore
t: (Int; 3) = (1, 2, 3)
assert (Int; 3) == (Int, Int, Int)
```

However, nonhomogeneous collections (such as tuples) can be converted to homogeneous collections (such as arrays) by upcasting, intersecting, and so on.
This is called equalization.

```python,checker_ignore
(Int, Bool, Str) can be [T; 3] where T :> Int, T :> Bool, T :> Str
```

```python
t: (Int, Bool, Str) = (1, True, "a") # non-homogenous
a: [Int or Bool or Str; 3] = [1, True, "a"] # homogenous
b: [Show; 3] = [t.0, t.1, t.2] # homogenous
assert list(b.iter().map(x -> str x)) == ["1", "True", "a"] # OK
```

> __Note__: A method that converts the tuple itself, such as `t.try_into([Show; 3])`, is not implemented yet.

## Unit

A tuple with zero elements is called a __unit__. A unit is a value, but also refers to its own type.

```python
unit = ()
unit: ()
```

Unit is a superclass of all tuples.

```python
u0: () = (1, 2)
u1: () = ("a", 1)
```

The use of this object is for procedures with no arguments and no return value, etc. Erg subroutines must have arguments and a return value. However, in some cases, such as a procedure, there may be no meaningful arguments or return value, only side effects. In such cases, we use units as "meaningless, formal values.

```python
p!() =
    print! "Hello, world!"
    ()
p!: () => () # The parameter part is part of the syntax, not a tuple
```

However, Python tends to use `None` instead of units in such cases. `print!` also returns `None`, so without the last line `p!` would be of type `() => NoneType`.
In Erg, you should use `()` when you are sure from the beginning that the operation will not return a meaningful value, such as in a procedure, and return `None` when there is a possibility that the operation will fail and you will get nothing, such as when retrieving an element.

<p align='center'>
    <a href='./12_container_ownership.md'>Previous</a> | <a href='./14_record.md'>Next</a>
</p>
