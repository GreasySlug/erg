# Basic syntax for types

## Type specification

In Erg, the type of a variable can be specified after `:` as follows. This can be done at the same time as an assignment.

```python
i: Int # Declare the variable i to be of type Int
i: Int = 1
j = 1 # type specification can be omitted
```

For simple variable assignments, most type specifications can be omitted.
Type specifications are more useful when defining subroutines and types.

```python
# Type specification for parameters
f x, y: List Int = ...
T X, Y: List Int = ...
```

Note that in the above case, `x, y` are both `List Int`.

```python
# The value of a capital variable must be a constant expression
f X: Int = X
```

Alternatively, if you don't need complete information about the type argument, you can omit it with `_`.

```python
g v: [T; _] = ...
```

Note, however, `_` at a type specification implies `Obj`.

```python,compile_fail
f x: _, y: Int = x + y # TypeError: + is not implemented between Obj and Int
```

## Type ascription

Erg can explicitly indicate the type of any expression as well as variables. This syntax is called type ascription.

```python
f(s: Str): Nat = len s

x: Nat = 1 # type specification of a variable
y = f("a": Str)
z = x + (y as Nat) # `as` can be used, too
```

The specified type has to be a supertype of the type of the expression.

```python,compile_fail
s = "a"
s: Nat # TypeError: the type of s is mismatched
```

## Subtype specification

In addition to the `:` (type declaration operator), Erg also allows you to specify the relationship between types by using `<:` (partial type declaration operator).
The left side of `<:` can only specify a class. Use `Subtypeof` or similar operators to compare structural types.

This is also often used when defining subroutines or types, rather than simply specifying variables.

```python
# Subtype specification of an argument
f|T <: Int|(x: T) = x

# The required attribute `.Iter` is a type
MyIterable T = Trait {
    .Iter = Type;
    .iter = (self: Self) -> .Iter
}
```

A subtype specification of a required attribute limits what this type can be.

> __Note__: This is not implemented yet.

```python,checker_ignore
MyIterable T = Trait {
    .Iter = {Iterator}; # {Iterator} == {I: Type | I <: Iterator}
    .iter = (self: Self) -> .Iter
}
```

You can also use a subtype specification when defining the methods of a class to statically check whether the class is a subtype of the specified type.

```python
# Class C is a subtype of Show
C = Class {.x = Int}
C|<: Show|.
    __str__(ref(self)) = "C(\{self.x})" # Show's required attributes.

c = C.new {.x = 1}
assert c.__str__() == "C(1)"
```

You can also specify a subtype only in specific cases.

```python
K T = Class {.x = T}
K(T).
    get self = self.x
K(Int)|<: Show|.
    __str__(ref(self)) = "K(\{self.x})"

k = K(Int).new {.x = 1}
assert k.get() == 1
assert k.__str__() == "K(1)"
```

Subtype specification is recommended when implementing structural types.
This is because, due to the nature of structural subtyping, typo or type specification errors will not cause errors when implementing required attributes.

```python
C = Class()
C.
    __srt__(ref(self)) = "C" # Show is not implemented due to Typo (it is considered just a unique method).
```

```python,compile_fail
C = Class()
C|<: Show|.
    __srt__(ref(self)) = "C" # TypeError: __srt__ of C is not declared in Show
```

## Attribute definitions

Attributes can be defined for traits and classes only in modules.

```python
C = Class()
C.
    pub_attr = "this is public"
C::
    private_attr = "this is private"

c = C.new()
assert c.pub_attr == "this is public"
```

This syntax is called a batch definition, in which a newline is added after `C.` or `C::` and the definitions are grouped together below the indentation.
An attribute cannot be defined by an assignment.

```python,compile_fail
C = Class()
C.pub_attr = "this is public" # SyntaxError: cannot assign to an attribute
```

## Aliasing

Types can be aliased. This allows long types, such as record types, to be shortened.

```python
Id = Int
Point3D = {x = Int; y = Int; z = Int}
IorS = Int or Str
Vector = List Int
```

Also, when displaying errors, the compiler will use aliases for composite types (in the above example, right-hand-side types other than the first) if they are defined.

However, only one alias of the same type is allowed per module, and multiple aliases will result in a warning.
This means that types with different purposes should be defined as separate types.
The purpose is also to prevent adding aliases on top of types that already have aliases.

> __Note__: The warning is not implemented yet.

```python,compile_warn
Id = Int
UserId = Int # TypeWarning: duplicate aliases: Id and UserId

Ids = List Id
Ints = List Int # TypeWarning: duplicate aliases: Ids and Ints

IorS = Int or Str
IorSorB = IorS or Bool
IorSorB_ = Int or Str or Bool # TypeWarning: duplicate aliases: IorSorB and IorSorB_

Point2D = {x = Int; y = Int}
Point3D = Point2D and {z = Int}
Point = {x = Int; y = Int; z = Int} # TypeWarning: duplicate aliases: Point3D and Point
```

<p align='center'>
    <a href='./01_type_system.md'>Previous</a> | <a href='./03_trait.md'>Next</a>
</p>
