# Function type with default arguments

First, let's look at an example of using default arguments.

```python
f: (Int, Int, z := Int) -> Int
f x, y, z := 0 = x + y + z

g: (Int, Int, z := Int, w := Int) -> Int
g x, y, z := 0, w := 1 = x + y + z + w

fold(f: (Int, Int) -> Int, arr: List(Int), acc: Int := 0): Int =
    if len(arr) == 0:
        do: acc
        do: fold(f, arr[1..<len(arr)], f(acc, arr[0]))

assert fold(f, [1, 2, 3]) == 6
assert fold(g, [1, 2, 3]) == 9
```

Arguments after `:=` are default arguments.
The subtyping rules are as follows.

* `((X, y := Y) -> Z) <: (X -> Z)`
* `((X, y := Y, ...) -> Z) <: ((X, ...) -> Z)`

The first means that a function with default arguments can be identified with a function without.
The second means that any default argument can be omitted.

```python
f(x: Int, y: Int := 0, z: Int := 0): Int = x + y + z

_: Int -> Int = f
_: (Int, y := Int) -> Int = f
```

```python,compile_fail
g(x: Int): Int = x

_: (Int, y := Int) -> Int = g # TypeError: the reverse does not hold
```