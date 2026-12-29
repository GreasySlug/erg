# Function

A function is a block that takes an "argument", processes it, and returns it as a "return value". It is defined as follows.

```python
add x, y = x + y
```

```python
# or
add(x, y) = x + y
```

The names specified after a function name are called parameters.
In contrast, the objects passed to a function are called arguments.
The function `add` is a function that takes `x` and `y` as parameters and returns the sum of them, `x + y`.
The defined function can be called (applied/invoked) as follows.

```python
add x, y = x + y

assert add(1, 2) == 3
# or
z = add 1, 2
assert z == 3
```

## Colon application style

Functions are invoked like `f x, y, ...`, but if there are too many arguments for a single line, they can be applied using `:` (colon).

```python
f x, y = x + y
some_long_name_variable_1, some_long_name_variable_2 = 1, 2
some_long_name_variable_3, some_long_name_variable_4 = 3, 4

r = f some_long_name_variable_1 + some_long_name_variable_2, some_long_name_variable_3 * some_long_name_variable_4
assert r == 15
```

```python
f x, y = x + y
some_long_name_variable_1, some_long_name_variable_2 = 1, 2
some_long_name_variable_3, some_long_name_variable_4 = 3, 4

r = f some_long_name_variable_1 + some_long_name_variable_2:
    some_long_name_variable_3 * some_long_name_variable_4
assert r == 15
```

Codes above mean the same thing. This style is also useful when using `if` functions, for example.

```python
random = import "random"

cond = random.choice! [True, False]
result = if cond:
    do:
        log "True was chosen"
        1
    do:
        log "False was chosen"
        0
```

After `:`, no code other than comments may be written, and must always be on a new line.
Also, you cannot use `:` immediately after a function. Only `do` and `do!` can do this.

```python,compile_fail
# NG
f:
    x
    y
```

```python
f x, y = x + y

# Ok
r = f(
    1,
    2
)
assert r == 3
```

## Keyword Arguments

If a function is defined with a large number of parameters, there is a danger of passing the arguments in the wrong order.
In such cases, it is safe to call the function using keyword arguments.

```python
f x, y, z, w, v, u: Int = [x, y, z, w, v, u]
```

The functions defined above have many arguments and are arranged in a confusing order. You should not create such a function, but you may encounter such code when using code written by others. Therefore, we use keyword arguments. If you use keyword arguments, the values are passed from the name to the correct argument, even if they are in the wrong order.

```python
f x, y, z, w, v, u: Int = [x, y, z, w, v, u]

l = f u := 6, v := 5, w := 4, x := 1, y := 2, z := 3
assert l == [1, 2, 3, 4, 5, 6]
```

## Default parameters

Default parameters are used when some parameters are mostly fixed and you want to be able to omit them.

Default parameters are specified by `:=`(default-assign operator). If `base` is not specified, assign `math.e` to `base`.

```python
math = import "math"

math_log x: Ratio, base := math.e = math.log(x, base)

assert math_log(100, 10).nearly_eq(2.0f64)
assert math_log(100).nearly_eq(math_log(100, math.e))
```

Note that there is a distinction between specifying no argument and assigning `None`.

```python
p! x := 0 = print! x
p!(2) # 2
p!() # 0
p!(None) # None
```

Can also be used with type specification.

```python
f(x: Int, y: Int := 1) = x + y
assert f(1) == 2
```

> __Note__: A default value for a pattern is not implemented yet.

```python,checker_ignore
f [x, y] := [1, 2] = x + y
```

However, within the default arguments, it is not possible to call the procedures (described later).

```python,compile_fail
p! x = x
f x := p! 1 = x # NG
```

Also, the argument just defined cannot be used as the value passed to the default argument.

```python,compile_fail
f x := 1, y := x = x + y # NG
```

## Variable-length arguments

The `log` function, which outputs a log (record) of its arguments, can take any number of arguments.

```python
log "Hello", "World", "!" # Hello World !
```

To define such a function, add `*` to a parameter. This way, the function receives arguments as a variable-length array.

```python
f! *x: Int =
    for! x, i =>
        print! i

# x == [1, 2, 3, 4, 5]
f! 1, 2, 3, 4, 5
```

## Function definition with multiple patterns

```python
fib n: Int =
    match n:
        0 -> 0
        1 -> 1
        n -> fib(n - 1) + fib(n - 2)
assert fib(10) == 55
```

Functions like the one above, where `match` appears directly under the definition, can be rewritten as follows.

```python
fib 0 = 0
fib 1 = 1
fib(n: Int): Int = fib(n - 1) + fib(n - 2)
assert fib(10) == 55
```

Note that a function definition with multiple patterns is not so-called overloading (multiple definition); a function has only a single definition. In the example above, `n` must be of the same type as `0` or `1`. Also, as with `match`, pattern matching is done from top to bottom.

If instances of different classes are mixed, the last definition should specify that the function argument is of type `Or`.

```python
f "aa" = 1
f 1 = 2
f x: Int or Str = 3

assert f("aa") == 1
assert f(1) == 2
assert f("b") == 3
```

If the patterns do not cover a type such as `Int`, the function accepts only the values that they do cover.

```python,compile_fail
fib 0 = 0
fib 1 = 1
fib 2 # TypeError: expected {0, 1}, but found 2
```

Like `match`, the patterns must be exhaustive when the type of the parameter is given.

```python,compile_fail
fib(n: Int): Int =
    match n: # TypeError: not all patterns of type Int are covered
        0 -> 0
        1 -> 1
```

It can be made exhaustive by explicitly specifying a narrower type, an enum type or a [refinement type](./type/12_refinement.md) described later.

```python
fib(n: {0, 1}): Int =
    match n:
        0 -> 0
        1 -> 1
# OK
```

## Recursive functions

A recursive function is a function that includes itself in its definition.

As a simple example, let us define a function `factorial` that performs a factorial calculation. Factorial is a computation that "multiplies all positive numbers less than or equal to".
The factorial of 5 is `5*4*3*2*1 == 120`.

```python
factorial n: Nat =
    match n:
        0 -> 1
        n -> n * factorial(n - 1)
assert factorial(5) == 120
```

First, from the definition of factorial, the factorial of 0 is 1. So is the factorial of 1, `1*1`.
In turn, the factorial of 2 is `2*1 == 2`, the factorial of 3 is `3*2*1 == 6`, and the factorial of 4 is `4*3*2*1 == 24`.
If we look closely, we can see that the factorial of a number n is the factorial of the preceding number n-1 multiplied by n.
Putting this into code, we get `n * factorial(n - 1)`.
Since the definition of `factorial` contains itself, `factorial` is a recursive function.

As a reminder, if you do not add a type specification, it is inferred like this.

```python
# |R1 :> Nat, R :> Nat|(n: Mul(R) and Eq and Sub(R1)) -> R
factorial n =
    if n == 0:
        do 1
        do n * factorial(n - 1)
assert factorial(5) == 120
```

However, even if you can reason about it, you should explicitly specify the type of the recursive function. In the example above, a code like ``factorial(-1)`` would pass the type checking, but

```python,checker_ignore
factorial(-1) == -1 * factorial(-2) == -1 * -2 * factorial(-3) == ...
```

and this computation does not stop. Recursive functions must carefully define the range of values or you may end up in an infinite loop.
So the type specification also helps to avoid accepting unexpected values.

```python,compile_fail
factorial n: Nat =
    match n:
        0 -> 1
        n -> n * factorial(n - 1)
factorial(-1) # TypeError: expected Nat, but found -1
```

## High-order functions

A higher-order function is a function that takes a function as its parameter or return value.
For example, a higher-order function that takes a function as its parameter can be written as follows

```python
arg_f = i -> log i
higher_f(x: (Int -> NoneType)) = x 10
higher_f arg_f # 10
```

Of coursers, it is possible to take return value  as a function.

```python
add(x): (Int -> Int) = y -> x + y
add_ten = add(10) # y -> 10 + y
add_hundred = add(100) # y -> 100 + y
assert add_ten(1) == 11
assert add_hundred(1) == 101
```

By taking functions as parameters and return values in this way, more flexible expressions can be defined with functions.

## Compile-time functions

A function name begins with an uppercase letter to indicate a compile-time function. User-defined compile-time functions must have all arguments as constants and must specify their types.
Compile-time functions are limited in what they can do. Only constant expressions can be used in compile-time functions, i.e., only some operators (such as quadrature, comparison, and type construction operations) and compile-time functions. Arguments to be passed must also be constant expressions.
In return, the advantage is that the computation can be done at compile time.

```python
Sum(X, Y: Nat): Nat = X + Y
assert Sum(1, 2) == 3

Factorial 0 = 1
Factorial(X: Int): Int = X * Factorial(X - 1)
F10: {3628800} = Factorial(10) # computed at compile time
assert F10 == 3628800
```

```python,compile_fail
math = import "math"

Sin(X: Float): Float = math.sin X
Sin1 = Sin 1.0f64 # NotConstExpr: this function is not computable at compile time
```

A class defined in the program can be used as well. Its constructor builds the instance at compile time, and an operator the class defines (`__add__` for `+`, `__neg__` for `-`, ...) or any other pure method of the class is run on that instance, as long as the method's body is itself a constant expression.

```python
Vec2 = Class {.x = Int; .y = Int}
Vec2|<: Add(Vec2)|.
    Output = Vec2
    __add__ self, other: Vec2 = Vec2 {.x = self.x + other.x; .y = self.y + other.y}
Vec2.
    norm1 self = abs(self.x) + abs(self.y)

Sum = Vec2.new({.x = 1; .y = 2}) + Vec2.new({.x = 10; .y = 20})
assert Sum.norm1() == 33
```

Compile-time functions are also used in polymorphic type definitions.

```python
MyOption T: Type = T or NoneType

x: MyOption Int = 1
y: MyOption Int = None
```

Compile-time function parameters must have different names from any constants already defined. If the names are the same, it will be interpreted as a constant pattern.

```python,compile_fail
One = 1
# One is not a parameter but a constant (1)
F One = None
F 2 # TypeError: expected {1}, but found 2
```

## Appendix: Function Comparison

Erg does not define `==` for functions. This is because there is no structural equivalence algorithm for functions in general.

```python,compile_fail
f = (x: Int) -> (x + 1)**2
g = (x: Int) -> x**2 + 2x + 1

assert f == g # TypeError: cannot compare functions
```

Although `f` and `g` always return the same result, it is extremely difficult to make that determination. We have to teach algebra to the compiler.
So Erg gives up on function comparisons entirely, and `(x -> x) == (x -> x)` also results in a compile error. This is a different specification from Python and should be noted.

```python,checker_ignore
# Python, weird example
f = lambda x: x
assert f == f
assert (lambda x: x) != (lambda x: x)
```

## Appendix2: ()-completion

```python
f x: Obj = None
# will be completed to
# f(x: Obj) = None

f 1
# will be completed to
f(1)

f((1, 2)) # OK
```

```python,compile_fail
f x: Obj = None

f 1, 2 # TypeError: too many arguments for f: it takes 1, but 2 were passed
f(1, 2) # TypeError: too many arguments for f: it takes 1, but 2 were passed
```

The function type `T -> U` is actually the syntax sugar of `(T,) -> U`.

<p align='center'>
    <a href='./03_declaration.md'>Previous</a> | <a href='./05_builtin_funcs.md'>Next</a>
</p>
