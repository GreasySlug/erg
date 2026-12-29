# Special types (Self, Super)

`Self` represents its own type. You can just use it as an alias.

```python
C = Class {.x = Int}
C.
    new x: Int = Self {.x = x}
    next(self): Self = Self.new(self.x + 1)

assert C.new(1).next().x == 2
```

Note that the meaning of `Self` is to change in derived types (it refers to the own type).

> __Note__: This is not implemented yet. In an inherited method, `Self` still refers to the class that defines the method.

```python,checker_ignore
@Inheritable
C = Class()
C.
    new_self() = Self.new()
    new_c() = C.new()
D = Inherit C

assert classof(D.new_self()) == D
assert classof(D.new_c()) == C
```

`Super` represents the type of the base class. The method itself refers to the base class, but the instance uses its own type.

> __Note__: `Super` is not implemented yet. Use the name of the base class instead.

```python,checker_ignore
@Inheritable
C = Class()

D = Inherit(C)
D.
    new_super() = Super.new()
    new_c() = C.new()

assert classof(D.new_super()) == D
assert classof(D.new_c()) == C
```

## special type variables

`Self` can be used as a type variable in structured types and traits. This refers to classes that are subtypes of that type. That is, `Self` in type `T` means `Self <: T`.

```python
Successor = Trait {
    .succeed = (self: Self) -> Self
}

Counter = Class {.count = Int}
Counter|<: Successor|.
    succeed self = Counter.new {.count = self.count + 1}

c = Counter.new {.count = 1}
assert c.succeed().count == 2
```

A trait applied to `Self` can be used as the base of another trait.

> __Note__: This is not implemented yet. Write the bound as `T <: Add(T)` instead.

```python,checker_ignore
ClosedAdd = Subsume Add(Self)
```

```python
add|T <: Add(T)|(l: T, r: T) = l + r
assert add(1, 2) == 3
```