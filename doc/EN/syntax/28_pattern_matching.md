# pattern matching, refutable

## Patterns available in Erg

### variable pattern

```python
# basic assignments
i = 1
# with type
j: Int = 1
# with anonymous type
k: {1, 2, 3} = 2

# functions
f x = x + 1
# with a type bound
g|T <: Add(Int)|(x: T) = x + 1
# (anonymous) function
h = x -> x + 1
fn: Int -> Int = x -> x + 1

# higher-order type
a: [Int; 4] = [0, 1, 2, 3]
# or
b: List Int, 4 = [0, 1, 2, 3]
```

### Literal patterns

```python
i = 1
# A TypeError is raised if `i` cannot be determined to be 1 at compile time.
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
assert fib(10) == 55
```

### constant pattern

```python
cond=False
match! cond:
    True => print! "cond is True"
    _ => print! "cond is False"

PI = 3.141592653589793
E = 2.718281828459045
num = PI
name = match num:
    PI -> "pi"
    E -> "e"
    _ -> "unnamed"
assert name == "pi"
```

### Refinement pattern

```python
f(M: Nat, N: Nat | N >= 1) = M + N
# this is the same as
g(M: Nat, N: {I: Nat | I >= 1}) = M + N
assert f(1, 1) == g(1, 1)
```

```python,compile_fail
f(M: Nat, N: Nat | N >= 1) = M + N
f(1, 0) # TypeError: the type of f::N (the 2nd argument) is mismatched
```

A type argument can be restricted in the same way.

> __Note__: This is not implemented yet.

```python,checker_ignore
# these two are the same
List(T, N: {N | N >= 3})
List(T, N | N >= 3)
```

### discard (wildcard) pattern

```python
_ = 1
_: Int = 1
zero_ = 0
right(_, r) = r
```

If not constrained by context, `_` is of type `Obj`.

### Variable length patterns

It is used in combination with the tuple/array/record pattern described later.

```python
[i, *j] = [1, 2, 3, 4]
assert i == 1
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

f(x, y) = x + y
assert f(1, 2) == 3
```

### list pattern

```python
[i, j] = [1, 2]
[[k, l], _] = [[1, 2], [3, 4]]

length [] = 0
length [_, *rest] = 1 + length rest
assert length([1, 2, 3]) == 3
```

#### record pattern

Only the attributes that are written in the pattern are taken out. A pattern of one attribute needs a `;`, as `{j}` is a set.

```python
record = {.i = 1; .j = 2; .k = 3}
{j;} = record
assert j == 2

{sin; cos; tan} = import "math"

person = {.name = "John Smith"; .age = 20}
greeting = match person:
    {name; age} -> "\{name} is \{age}"
assert greeting == "John Smith is 20"

f {x; y} = x + y
assert f({.x = 1; .y = 2}) == 3
```

All attributes can be taken out at once with `{*}`.

> __Note__: This is not implemented yet.

```python,checker_ignore
{*} = import "math" # import all
```

### Data class pattern

```python
Point = Class {.x = Int; .y = Int}
p = Point::{.x = 1; .y = 2}
Point::{x; y} = p
assert x == 1 and y == 2
```

In the arms of `match`, instances are told apart by their class.

```python
Nil = Class()
Cons = Class {.head = Int; .rest = [Int; _]}
IntList = Nil or Cons

first(l: IntList): Int or NoneType =
    match l:
        (c: Cons) -> c.head
        _ -> None

assert first(Cons.new {.head = 1; .rest = [2, 3]}) == 1
assert first(Nil.new()) == None
```

The attributes of an instance can also be taken out there.

> __Note__: This is not implemented yet.

```python,checker_ignore
first(l: IntList): Int or NoneType =
    match l:
        Cons::{head; rest = _} -> head
        _ -> None
```

### enumeration pattern

*Actually, it's just an enumeration type

```python
x = 1
s = match x:
    (i: {1, 2}) -> "one or two: \{i}"
    _ -> "other"
assert s == "one or two: 1"
```

### range pattern

*Actually, it is just an interval type.

```python
# 0 <= i <= 1
i: 0.0..1.0 = 0.5
# 1 < a, b <= 2
[a, b]: [1<..2; 2] = [2, 2]
# 1 <= n <= 5
k = 3
s = match k:
    (n: 1..5) -> "one to five"
    _ -> "other"
assert s == "one to five"
```

> __Note__: Open intervals are only implemented for integers yet: `0.0<..<1.0` does not accept `0.5`.

### Things that aren't patterns, things that can't be patterned

A pattern is something that can be uniquely specified. In this respect pattern matching differs from ordinary conditional branching.

Condition specifications are not unique. For example, to check if the number `n` is even, the orthodox is `n % 2 == 0`, but you can also write `(n / 2).round() == n / 2`.
A non-unique form is not trivial whether it works correctly or is equivalent to another condition.

#### set

There is no set pattern. Because the set has no way to uniquely retrieve the elements.
You can retrieve them by iterator, but the order is not guaranteed.

<p align='center'>
    <a href='./27_object_system.md'>Previous</a> | <a href='./29_comprehension.md'>Next</a>
</p>
