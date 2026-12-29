# Projection Type

A projection type represents a type such as `Self.Item` in the following code.

```python
HasFirst = Trait {
    .Item = Type
    .first = (self: Self) -> .Item
}

Ints = Class {.elems = List(Int)}
Ints|<: HasFirst|.
    Item = Int
    first self = self.elems[0]
```

`HasFirst` is the trait of the types from which the first element can be taken. The declaration `.Item = Type` says that a type that implements the trait has an associated type `.Item`, and the entity of the `.Item` type, which is a projection type, is held by the type that implements `HasFirst`. Here, `Ints.Item` is `Int`.

A projection type can be used in type specifications. In the following example, the type of the return value depends on the type of the argument.

```python
HasFirst = Trait {
    .Item = Type
    .first = (self: Self) -> .Item
}

Ints = Class {.elems = List(Int)}
Ints|<: HasFirst|.
    Item = Int
    first self = self.elems[0]

first|C <: HasFirst|(c: C): C.Item = c.first()
assert first(Ints.new {.elems = [1, 2]}) + 1 == 2
```

The type ``Add(R)`` is a type that defines addition with some object of the type `R`. The type of the result is its associated type `.Output`.

```python
double|T <: Add(T)|(x: T): T.Output = x + x
assert double(2) == 4

_: Int.Output = 1
_: Str.Output = "a"
```
