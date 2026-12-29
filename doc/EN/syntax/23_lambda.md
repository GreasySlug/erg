# Anonymous function

Anonymous functions are a syntax for creating function objects on the fly without naming them.

```python
# `->` is an anonymous function operator
# same as `f x, y = x + y`
f = (x, y) -> x + y
# same as `g(x: Int, y: Int) = x + y`
g = (x: Int, y: Int) -> x + y

assert f(1, 2) == 3
assert g(1, 2) == 3
```

You can omit the `()` if there is only one argument.

```python
assert list(map(i -> i + 1, [1, 2, 3])) == [2, 3, 4]
f = (i, j) -> [i, j]
assert f(1, 2) == [1, 2]
```

In the case below it is `0..9, (i => ...)` and not `(0..9, i) => ...`.
Without parentheses, `->` and `=>` take only one parameter on the left side.

```python
for! 0..9, i =>
    print! i
```

To specify the type of the parameter, enclose it in `()`.

```python
for! 0..9, (i: Int) =>
    print! i
```

In anonymous functions, there is a difference in parsing due to whitespace.

```python
Id T: Type = T

# In this case, interpreted as `Id(() -> Int)`
i: Id () -> Int = () -> 1
assert i() == 1
# in this case it is interpreted as (Id(Int)) -> Int
k: Id(Int) -> Int = (x: Int) -> x
assert k(1) == 1
```

The same rule passes a lambda to a function without extra parentheses: a space before `(` makes the parenthesized part the lambda's parameters, not the call's arguments.

```python
# `map((x: Int) -> x + 1, [1, 2, 3])`
xs = map (x: Int) -> x + 1, [1, 2, 3]
assert list(xs) == [2, 3, 4]
```

Anonymous functions can be used without arguments.

```python
# `=>` is an anonymous procedure operator
p! = () => print! "`p!` was called"
# `() ->`, `() =>` have syntax sugar `do`, `do!`
q! = do! print! "`q!` was called"
p!() # `p!` was called
q!() # `q!` was called
```

No-argument functions can be used for lazy initialization.

```python
time = import "time"

now = if! True:
    do!:
        time.sleep! 0.1f64
        time.time!()
    do! 0.0f64
```

You can also type and pattern match. Because of this, the `match` function is mostly implemented with the power of anonymous functions.
Anonymous functions given as arguments to the `match` function are tried in order from the top. So, you should describe the special cases at the top and the more general cases at the bottom. If you get the order wrong, the compiler will issue a warning (if possible).

```python
describe(n: Int or Str) =
    match n:
        0 -> "zero" # if equal to 0
        (i: 1..10) -> "from 1 to 10" # Int from 1 to 10
        (i: Int) -> "Int"
        _ -> "other" # If none of the above apply. match must cover all patterns

assert describe(0) == "zero"
assert describe(5) == "from 1 to 10"
assert describe(100) == "Int"
assert describe("a") == "other"
```

Error handling is also generally done using `?` or `match`.

```python
half(x: Int): Result Int = if x % 2 == 0, do x // 2, do Error "not even"

res = match half(4):
    (i: Int) -> i
    (err: Error) -> panic err.msg
assert res == 2

quarter(x: Int): Result Int =
    y = half(x)? # returns the error if there is one
    half(y)
q = quarter(8)
assert q in Int
assert q == 2
```

## Anonymous polymorphic functions

```python
# same as id|T|(x: T) = x
id = |T|(x: T) -> x
assert id(1) == 1
```

<p align='center'>
    <a href='./22_naming_rule.md'>Previous</a> | <a href='./24_subroutine.md'>Next</a>
</p>
