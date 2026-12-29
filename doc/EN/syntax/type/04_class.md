# Class

A class in Erg is roughly a type that can create its own elements (instances).
Here is an example of a simple class.

```python
Person = Class {.name = Str; .age = Nat}
Person.
    new name, age = Self {.name = name; .age = age}

john = Person.new "John Smith", 25
print! john # <Person object>
print! classof(john) # <class 'Person'>
```

The type given to `Class` (normally a record type) is called the requirement type (in this case `{.name = Str; .age = Nat}`).
Instances can be created with `<Class name>.new {<attribute name> = <value>; ...}`.
`{.name = "John Smith"; .age = 25}` is just a record, but it is converted to a `Person` instance by passing it to the constructor / `Person.new`.
The subroutine that creates such an instance is called a constructor.
In the class above, the `.new` method is defined so that field names, etc. can be omitted.

Note that the following definition without line breaks will result in an error: it is taken as a definition of `Person`.

```python,compile_fail
Person = Class {.name = Str; .age = Nat}
Person.new name, age = Person::{.name; .age} # AssignError: variable Person cannot be assigned more than once
```

## Newtype notation

You can define a class `C` by `C = Class T` for a non-record type `T`. This is a short-hand notation, which is equivalent to `C = Class {base = T}`.
This is to simplify the definition of the so-called "new type pattern".
Also, the constructor/`new` can be passed directly to a `T` type object without wrapping it in a record.

```python
Id = Class {base = Int}
i = Id.new {base = 1}
# ↓
Id2 = Class Int
j = Id2.new 1
```

## Instance and class attributes

In Python and other languages, instance attributes are often defined on the block side as follows, but note that such writing has a different meaning in Erg.

```python,checker_ignore
# Python
class Person:
    name: str
    age: int
```

```python
# In Erg, this notation implies the definition of a class attribute (not an instance attribute)
Person = Class()
Person.
    name: Str = "John"
    age: Int = 20
```

```python
# Erg code for the Python code above
Person = Class {
    .name = Str;
    .age = Nat
}
```

Element attributes (attributes defined in a record) and type attributes (also called instance/class attributes, especially in the case of classes) are completely different things. Type attributes are attributes of the type itself. An element of a type refers to a type attribute when it does not have the desired attribute in itself. An element attribute is a unique attribute directly possessed by the element.
Why is this distinction made? If all attributes were element attributes, it would be inefficient to duplicate and initialize all attributes when the object is created.
In addition, dividing the attributes in this way clarifies roles such as "this attribute is shared" and "this attribute is held separately".

The example below illustrates this. The attribute `species` is common to all instances, so it is more natural to use it as a class attribute. However, the attribute `name` should be an instance attribute because each instance should have it individually.

```python
Person = Class {name = Str}
Person::
    species = "human"
Person.
    describe() =
        log "species: \{Person::species}"
    greet self =
        log "Hello, My name is \{self::name}."

Person.describe() # species: human

john = Person.new {name = "John"}
john.greet() # Hello, My name is John.

alice = Person.new {name = "Alice"}
alice.greet() # Hello, My name is Alice.
```

A method that takes `self` needs an instance, and one that does not take it is called on the class.

```python,compile_fail
Person = Class {name = Str}
Person.
    greet self =
        log "Hello, My name is \{self::name}."

Person.greet() # TypeError: missing 1 argument for Person.greet: self
```

Incidentally, if an instance attribute and a type attribute have the same name, the compiler gives a warning. This is to avoid confusion.

```python,compile_warn
C = Class {.i = Int}
C.
    i = 1 # NameWarning: an instance attribute named i already exists
```

## Class, Type

The question "What is the type of `1`?" requires a slightly longer answer.

There is only one __class__ `Nat` from which `1` belongs. The class to which an object belongs can be obtained by `classof(obj)` or `obj.__class__`.
In contrast, there are countless __types__ to which `1` belongs. Examples are `{1}, {0, 1}, 0..12, Nat, Int, Ratio`.
The reason an object can belong to more than one type is that Erg has a subtype system. `Nat` is a subtype of `Int` and `Int` is a subtype of `Ratio`.

## Difference from structural types

We said that a class is a type that can generate its own elements, but that is not a strict description. In fact, a record type + patch can do the same thing.

```python
Person = {.name = Str; .age = Nat}
PersonImpl = Patch Person
PersonImpl.
    new name, age: Nat = {.name; .age}

john = PersonImpl.new("John Smith", 25)
assert john.name == "John Smith"
```

There are four advantages to using classes.
The first is that the constructor is validity checked, the second is that it is more performant, the third is that you can use notational subtypes (NSTs), and the fourth is that you can inherit and override.

We saw earlier that record type + patch can also define a constructor (of sorts), but this is of course not a legitimate constructor. This is of course not a legitimate constructor, because it can return a completely unrelated object even if it calls itself `.new`. In the case of a class, `.new` is statically checked to see if it produces an object that satisfies the requirements.

~

Type checking for classes is simply a matter of checking the object's `. __class__` attribute of the object. So it is fast to check if an object belongs to a type.

~

Erg enables NSTs in classes; the advantages of NSTs include robustness.
When writing large programs, it is often the case that the structure of an object is coincidentally matched.

```python
Dog = {.name = Str; .age = Nat}
DogImpl = Patch Dog
DogImpl.
    bark self = log "\{self.name}: Yelp!"

Person = {.name = Str; .age = Nat}
PersonImpl = Patch Person
PersonImpl.
    greet self = log "Hello, my name is \{self.name}."

john = {.name = "John Smith"; .age = 20}
john.greet() # Hello, my name is John Smith.
john.bark() # John Smith: Yelp!
```

The structure of `Dog` and `Person` is exactly the same, but it is obviously nonsense to allow animals to greet and humans to bark.
The former is impossible, so it is safer to make it inapplicable. In such cases, it is better to use classes.

```python,compile_fail
Dog = Class {.name = Str; .age = Nat}
Dog.
    bark self = log "\{self.name}: Yelp!"

Person = Class {.name = Str; .age = Nat}
Person.
    greet self = log "Hello, my name is \{self.name}."

john = Person.new {.name = "John Smith"; .age = 20}
john.greet()
john.bark() # TypeError: `Dog` is expected, but `Person` is found
```

Another feature is that the type attributes added by the patch are virtual and are not held as entities by the implementing class.
That is, `T.x`, `T.bar` are objects that can be accessed (compile-time bound) by types compatible with `{.i = Int}`, and are not defined in `{.i = Int}` or `C`.
In contrast, class attributes are held by the class itself. Therefore, they cannot be accessed by classes that are not in an inheritance relationship, even if they have the same structure.

```python
C = Class {.i = Int}
C.
    foo self = self.i

T = Patch {.i = Int}
T.
    x = 1
    bar self = self.i

c = C.new {.i = 1}
assert "foo" in c.__dir__()
assert "bar" notin c.__dir__()

assert T.x == 1
assert {.i = 1}.x == 1
print! T.bar # <function bar>
assert {.i = 1}.bar() == 1
```

```python,compile_fail
C = Class {.i = Int}

T = Patch {.i = Int}
T.
    bar self = self.i

C.bar # AttributeError: ClassType object has no attribute bar
```

## Difference from Data Class

There are two types of classes: regular classes, which are generated with `Class(record)`, and data classes, which are generated with `Inherit(record)`.
The data class inherits the functionality of the record class and has features such as decomposition assignment, `==` and `hash` implemented by default, etc. On the other hand, the data class has its own equivalence relation and format display.
On the other hand, if you want to define your own equivalence relations or formatting displays, you should use the normal class.

```python
C = Class {i = Int}
c = C.new {i = 1}
print! c # <C object>
```

```python,compile_fail
C = Class {i = Int}
c = C.new {i = 1}
d = C.new {i = 2}
c == d # TypeError: the type of `==`::lhs (the 1st argument) is mismatched (expected: Eq)
```

> __Note__: Data classes are not implemented yet. The definition is accepted, but no instance can be created.

```python,checker_ignore
D = Inherit {i = Int}
e = D::{i = 1} # same as `e = D.new {i = 1}`
f = D::{i = 2}
print! e # D(i=1)
assert e != f
```

## Enum Class

To facilitate defining classes of type `Or`, an `Enum` is provided.
Each type can be accessed as `XorY.X`, `XorY.Y` and the constructor can be obtained as `X.new |> XorY.new`.

> __Note__: `Enum` and the composition of constructors are not implemented yet.

```python,checker_ignore
X = Class()
Y = Class()
XorY = Enum X, Y

x1 = XorY.new X.new()
x2 = (X.new |> XorY.new)()
x3 = (Y.new |> XorY.new)()
assert x1 == x2
assert x1 != x3
```

The same can be written with the newtype notation. The object is accessed by `::base`.

```python
X = Class()
Y = Class()
XorY = Class X or Y
XorY.
    is_x self =
        match self::base:
            (_: X) -> True
            _ -> False

x = XorY.new X.new()
y = XorY.new Y.new()
assert x.is_x()
assert not y.is_x()
```

## Class Relationships

A class is a subtype of the traits it implements. An object of the class can be used where the trait is required, but not the other way around.

```python
T = Trait {.foo = Int}
C = Class()
C|<: T|.
    foo = 1

get_foo x: T = x.foo
assert get_foo(C.new()) == 1
```

A class is also a subtype of a requirement type. Methods (including patch methods) of the requirement type can be used in the class.

> __Note__: This is not implemented yet.

```python,checker_ignore
C = Class {.i = Int}

T = Patch {.i = Int}
T.
    bar self = self.i

assert C.new({.i = 1}).bar() == 1
```

<p align='center'>
    <a href='./03_trait.md'>Previous</a> | <a href='./05_inheritance.md'>Next</a>
</p>
