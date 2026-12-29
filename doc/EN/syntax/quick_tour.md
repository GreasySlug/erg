# Quick Tour

The documentation below `syntax` is written with the aim of being understandable even for programming beginners.
For those who have already mastered languages ​​such as Python, Rust, Haskell, etc., it may be a bit verbose.

So, here's an overview of the Erg grammar.
Please think that the parts not mentioned are the same as Python.

## Basic calculation

Erg has a strict type. However, types are automatically casting if subtypes due to the flexibility provided by classes and traits (see [API](../API) for details).

In addition, the numeric types `Nat`, `Int` and `Ratio` can be calculated for each other. (`Float` cannot be mixed with them implicitly, convert it with `float`, `int`, etc.)

```python
a = 1 # 1: Nat
b = a - 10 # -9: Int
c = b / 2 # -4.5: Ratio
d = c * 0 # 0: Ratio
e = a // 2 # 0: Nat
assert b == -9
assert c == -4.5
assert d == 0
assert e == 0
```

If you do not want to allow unexpected type widening, you can specify the type at declaration time to detect them as errors at compile time.

```python,compile_fail
a = 1
b: Int = a / 2 # TypeError: the type of b is mismatched
```

The error message looks like this:

```console
Error[#0041]: File <stdin>, line 2, <module>::b

2 | b: Int = a / 2
  :      |- expected: Int
  :      `- but found: {i: Ratio | (i >= 0) and (i <= 1)}

TypeError: the type of b is mismatched
```

## Boolean type

`True` and `False` are singletons of the Boolean type, but they can also be cast to the Int type.

Therefore, they can be compared with numbers, but comparisons with other types will result in an error.

```python
assert True == 1
assert False == 0
assert True == 1.0
```

```python,compile_fail
True == "a" # TypeError: the type of `==`::rhs (the 2nd argument) is mismatched
```

## Variables, constants

Variables are defined with `=`. As with Haskell, variables once defined cannot be changed. However, it can be shadowed in another scope.

```python
i = 0
if True, do:
    i = 1
    assert i == 1
assert i == 0
```

Anything starting with an uppercase letter is a constant. Only things that can be computed at compile time can be constants.
Also, a constant is identical in all scopes since its definition.
This property allows constants to be used in pattern matching.

```python
random = pyimport "random"

PI = 3.141592653589793
match! random.choice!([1.0, 2.0, 3.141592653589793]):
    PI => print! "You get PI, it's a miracle!"
    _ => print! "You get another number"
```

## declaration

Unlike Python, only the variable type can be declared first.
Of course, the declared type and the type of the object actually assigned to must be compatible.

```python
i: Int
i = 10
```

## Functions

You can define it just like in Haskell.

```python
fib 0 = 0
fib 1 = 1
fib n = fib(n - 1) + fib(n - 2)
assert fib(10) == 55
```

An anonymous function can be defined like this:

```python
succ = i -> i + 1
assert succ(1) == 2
assert [1, 2, 3].map(i -> i + 1).to_list() == [2, 3, 4]
```

## operator

The Erg-specific operators are:

### mutating operator (!)

It's like `ref` in Ocaml.

```python
i = !0
i.update! x -> x + 1
assert i == 1
```

## Procedures

Subroutines with side effects are called procedures and are marked with `!`.
Functions are subroutines that do not have side effects (pure).

You cannot call procedures in functions.
This explicitly isolates side effects.

```python
print! 1 # 1
```

## generic function (polycorrelation)

```python
id|T|(x: T): T = x
i: Int = id 1
s: Str = id "a"
```

## Records

You can use the equivalent of records in ML-like languages ​​(or object literals in JS).

```python
p = {.x = 1; .y = 2}
assert p.x == 1
```

## Ownership

Ergs are owned by mutable objects (objects mutated with the `!` operator) and cannot be rewritten from multiple places.

```python,compile_fail
i = !0
j = i
assert j == 0
i # MoveError: i was moved in line 2
```

Immutable objects, on the other hand, can be referenced from multiple places.

## Visibility

Prefixing a variable with `.` makes it a public variable and allows it to be referenced from external modules.

```python
# foo.er
.x = 1
y = 1
```

```python,checker_ignore
foo = import "foo"
assert foo.x == 1
foo.y # VisibilityError: y is a private variable
```

## Pattern matching

### Variable pattern

```python
# basic assignments
i = 1
# with type
j: Int = 1
# functions
f x = x + 1
g: Int -> Int = x -> x + 1
```

### Literal patterns

```python
i = 1
# if `i` cannot be determined to be 1 at compile time, TypeError occurs.
_: {1} = i
# simple pattern matching
x = 2
s = match x:
    1 -> "1"
    2 -> "2"
    _ -> "other"
assert s == "2"
# fibonacci function
fib 0 = 0
fib 1 = 1
fib n = fib(n - 1) + fib(n - 2)
```

### Constant pattern

```python
PI = 3.141592653589793
E = 2.718281828459045
num = PI
name = match num:
    PI -> "pi"
    E -> "e"
    _ -> "unnamed"
```

### Discard (wildcard) pattern

```python
_ = 1
_: Int = 1
right(_, r) = r
```

### Variable length patterns

Used in combination with the tuple/list/record pattern described later.

```python
[i, *j] = [1, 2, 3, 4]
assert j == [2, 3, 4]
first|T|(fst: T, *rest: T) = fst
assert first(1, 2, 3) == 1
```

### Tuple pattern

```python
(i, j) = (1, 2)
((k, l), _) = ((1, 2), (3, 4))
# If not nested, () can be omitted (1, 2 are treated as (1, 2))
m, n = 1, 2
```

### List pattern

```python
length [] = 0
length [_, *rest] = 1 + length rest
```

#### Record pattern

```python
{sin; cos; tan} = import "math"

person = {.name = "John Smith"; .age = 20}
greeting = match person:
    {name; age} -> "\{name} is \{age}"
assert greeting == "John Smith is 20"
```

### Data class pattern

```python
Point = Class {.x = Int; .y = Int}
p = Point::{.x = 1; .y = 2}
Point::{x; y} = p
assert x == 1 and y == 2
```

## Comprehensions

```python
odds = [i | i <- 1..10 | i % 2 == 1]
assert odds == [1, 3, 5, 7, 9]
```

## Class

Erg does not support multiple inheritance.

Classes are non-inheritable by default, and you must define inheritable classes with the `Inheritable` decorator.

```python
@Inheritable
Point2D = Class {.x = Int; .y = Int}

Point3D = Inherit Point2D, Additional := {.z = Int}
p = Point3D.new {.x = 1; .y = 2; .z = 3}
assert p.z == 3
```

## Trait

They are similar to Rust traits, but in a more literal sense, allowing composition and decoupling, and treating attributes and methods as equals.
Also, it does not involve implementation.

```python
HasArea = Trait {.area = (self: Self) -> Int}
HasName = Trait {.name = (self: Self) -> Str}
Shape = HasArea and HasName

Square = Class {.side = Int}
Square|<: HasArea|.
    area self = self.side * self.side
Square|<: HasName|.
    name _ = "square"

describe shape: Shape = "\{shape.name()}: \{shape.area()}"
assert describe(Square.new {.side = 3}) == "square: 9"
```

## Patch

You can retrofit a class or trait with an implementation.

````python
Invert = Patch Bool
Invert.
    invert self = not self

assert False.invert()
````

## Refinement types

A predicate expression can be type-restricted.

```python
Natural = {I: Int | I >= 0}

i: Natural = 1
```

## parametric type with value (dependent type)

```python
a: [Int; 3] = [1, 2, 3]
b: [Int; 4] = [4, 5, 6, 7]
c: [Int; 7] = a + b
```
