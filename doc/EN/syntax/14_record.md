# Record

A record is a collection that combines the properties of a Dict accessed by key and a tuple whose access is inspected at compile time.
If you know JavaScript, think of it as a (more enhanced) kind of object literal notation.

```python
john = {.name = "John"; .age = 21}

assert john.name == "John"
assert john.age == 21
assert john in {.name = Str; .age = Nat}
```

```python,compile_fail
john = {.name = "John"; .age = 21}
john["name"] # TypeError: john is not subscriptable
```

The `.name` and `.age` parts are called attributes, and the `"John"` and `21` parts are called attribute values.

The difference from JavaScript object literals is that they are not accessible as strings. That is, attributes are not just strings.
This is because access to the value is determined at compile-time, and because dictionaries and records are different things. In other words, `{"name": "John"}` is a Dict and `{name = "John"}` is a record.
So how should we use dictionaries and records?
In general, we recommend using records. Records have the advantages of being checked at compile-time for the existence of elements and of being able to specify __visibility_.
Specifying visibility is equivalent to specifying public/private in Java and other languages. For details, see [visibility](./21_visibility.md) for details.

```python,compile_fail
a = {x = 1; .y = x + 1}
assert a.y == 2
a.x # AttributeError: x is private
# Hint: declare as `.x`.
```

The above example may seem strange to someone familiar with JavaScript. Simply declaring `x` makes it inaccessible from the outside, and adding `.` makes it accessible from the outside.

An attribute holding an [`Option!`](../API/types/classes/Option!.md) can be replaced later.

```python
anonymous = {
    .name = Option!("Jane Doe");
    .age = 20
}
anonymous.name.set! "John Doe"
assert anonymous.name.get() == "John Doe"
```

A record can also have functions as its attributes.

```python
o = {
    .n = 2
    .double = (x: Int) -> x * 2
}

assert o.double(o.n) == 4
```

> __Note__: A method, that is, a function taking `self`, is not implemented yet for bare records. Use a [class](./type/04_class.md) for this.

```python,checker_ignore
o = {
    .i = !0
    .inc! ref! self = self.i.inc!()
}

assert o.i == 0
o.inc!()
assert o.i == 1
```

There is a notable syntax with respect to records. When all the attribute values of a record are classes (not structural types), the record itself behaves as a type with its own attributes as required attributes.
Such a type is called a record type. See the section [Record](../API/types/classes/Record.md) for more details.

```python
# record
john = {.name = "John"}
# record type
john: {.name = Str}
Person = {.name = Str}
john: Person

greet! n: Person =
    print! "Hello, I am \{n.name}"
greet! john # "Hello, I am John"

assert Person.name == Str
```

## Deconstructing a record

Records can be deconstructed as follows. Only public attributes can be extracted.

```python
record = {.x = 1; .y = 2}
{x = a; y = b} = record
assert a == 1
assert b == 2

describe(shape: Obj) =
    match shape:
        {x; y} -> "point (\{x}, \{y})"
        {radius = r;} -> "circle of radius \{r}"
        _ -> "other"
assert describe({.x = 2; .y = 3}) == "point (2, 3)"
assert describe({.radius = 1}) == "circle of radius 1"
assert describe(0) == "other"
```

> __Note__: A value as the pattern of an attribute (`{x = 0; y = 0}`) and the omission of the remaining attributes (`{x = 0; ...}`) are not implemented properly yet.

`x = ...` can also be abbreviated to `x` when there is a variable with the same name as the attribute, for example, `x = x` or `x = .x` to `x`, and `.x = .x` or `.x = x` to `.x`.
However, when there is only one attribute, it must be followed by `;` to distinguish it from a set.

```python
x = 1
y = 2
xy = {x; y}
a = 1
b = 2
ab = {.a; .b}
assert ab.a == 1
assert ab.b == 2

record = {.x;}
set_ = {x}
assert record.x == 1
assert 1 in set_
```

This syntax can be used to deconstructed a record and assign it to a variable.

```python
ab = {.a = 1; .b = 2}
# same as `{a = a; b = b} = ab`
{a; b} = ab
assert a == 1
assert b == 2
```

## Empty Record

An empty record is represented by `{=}`. An empty record is also its own class, like Unit.

```python
empty_record = {=}
empty_record: {=}
empty_record: Obj
empty_record: Structural {=}
xy = {x = 3; y = 5}
xy: Structural {=}
```

An empty record is different from an empty Dict `{:}` or empty set `{}`. In particular, note that it is the opposite of `{}` in meaning (in Python, `{}` is an empty dictionary, while in Erg it is `{:}`).
As an enumerated type, `{}` is an empty type that contains nothing in its elements. The `Never` type is a classification of this type.
Conversely, the structural type `Structural {=}` has no required instance attribute, so all objects are elements of it, as they are of `Obj`.
Therefore, a patch of `Structural {=}` adds methods to every object.

```python
AnyPatch = Patch Structural {=}
AnyPatch.
    is_int self = self in Int

assert 1.is_int()
assert not "a".is_int()
```

Note that no other type or class can be structurally equivalent to the `{}`, `Never` type, and it is an error if the user defines a type with `{}`, `Class {}` on the right side.
This prevents mistakes such as writing `1..10 and -10..-1`, which is empty, when it should be `1..10 or -10..-1`.

> __Note__: This check is not implemented yet.

```python,checker_ignore
Empty = Class {} # NG
```

## Instant Block

Erg has another syntax, instant block, which simply returns the last value evaluated. Attributes cannot be retained.

```python
x =
    x = 1
    y = x + 1
    y ** 3
assert x == 8
```

```python,compile_fail
y =
    .x = 1 # SyntaxError: cannot define a variable at the end of a block
```

## Data Class

A bare record (a record generated by a record literal) must be defined directly in the instance if you try to implement a method on its own.
This is inefficient, and as the number of attributes increases, error messages and the like become difficult to see and use.

```python,compile_fail
john = {
    .name = "John Smith"
    .greeting = () -> "Hello, my name is John Smith."
}
print! john + 1
# TypeError: + is not implemented for {.name = {"John Smith"}; .greeting = () -> {"Hello, my name is John Smith."}} and Int
```

So, in such a case, you can define a class whose base is a record. Such a class is called a data class.
This is described in [class](./type/04_class.md).

```python
Person! = Class {name = Str; age = Int!}
Person!.
    greet! ref self = print! "Hello, my name is \{self::name} and I am \{self::age} years old."
    inc_age! ref! self = self::age.update! x -> x + 1

john = Person!.new {name = "John Smith"; age = !20}
john.inc_age!()
john.greet!() # Hello, my name is John Smith and I am 21 years old.
```

```python,compile_fail
Person = Class {name = Str; age = Nat}

john = Person.new {name = "John Smith"; age = 20}
print! john + 1 # TypeError: + is not implemented for Person and Int
```

# Conversion with Dict

Dict, whose key is a string, and record can be mutually converted.
To convert a dict to a record, use the `as_record` method, and to convert a record to a dict, use the `as_dict` method.
However, `as_record` cannot be used if the key string cannot be determined at compile time. Also, the visibility of record attributes converted with `as_record` will be public.

```python
rec = {.name = "John Smith"; .age = 20}
dic = {"name": "John Smith", "age": 20}
assert rec.as_dict() == dic
assert rec == dic.as_record()
```

<p align='center'>
    <a href='./13_tuple.md'>Previous</a> | <a href='./15_set.md'>Next</a>
</p>
