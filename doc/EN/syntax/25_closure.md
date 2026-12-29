# Closure

Erg subroutines have a feature called a "closure" that captures external variables.

```python
outer = 1
f x = outer + x
assert f(1) == 2
```

As with immutable objects, mutable objects can also be captured.

```python
total = !0
for! 1..<10, i =>
    total.inc! i
assert total == 45

p! x: Nat =
    total.inc! x
p! 1
assert total == 46
```

Note, however, that functions cannot capture mutable objects.
If a mutable object can be referenced in a function, you can write code like the following.

```python,compile_fail
# !!! This code actually gives an error !!!
i = !0
f x: Int = i + x # HasEffect: cannot access a mutable object in a function
assert f(1) == 1
i.inc! 1
assert f(1) == 2
```

The function should return the same value for the same arguments, but the assumption is broken.
Note that `i` is evaluated only at call time.

If you want the contents of the mutable object at the time the function was defined, make an immutable object of it with a conversion function (`int`, `str`, ...).

```python
i = !0
immut_i = int i
f x: Int = immut_i + x
assert f(1) == 1
i.inc! 1
assert f(1) == 1
```

## avoid mutable state, functional programming

```python
# Erg
total = !0
for! 1..<10, i =>
    total.inc! i
assert total == 45
```

The equivalent program above can be written in Python as follows:

```python,checker_ignore
# Python
total = 0
for i in range(1, 10):
    total += i
assert total == 45
```

However, Erg recommends a simpler notation.
Instead of carrying around state using subroutines and mutable objects, use a style of localizing state using functions. This is called functional programming.

```python
# Functional style
total = sum(1..<10)
assert total == 45
```

The code above gives exactly the same result as before, but you can see that this one is much simpler.

The `reduce` method can be used to do more than sum.
`reduce` is an iterator method that executes the function given as the second argument for each iteration.
The initial value of the counter that accumulates results is the first argument, and it is accumulated in `acc`.

```python
# start with 0
total = (1..<10).iter().reduce(0, (acc, i) -> acc + i)
assert total == 45
```

Erg is designed to be a natural succinct description of programming with immutable objects.

<p align='center'>
    <a href='./24_subroutine.md'>Previous</a> | <a href='./26_module.md'>Next</a>
</p>
