# Mutable Type

By default all types in Erg are immutable, i.e. their internal state cannot be updated.
But you can of course also define mutable types. Mutable types are declared with `!`.

```python
Person! = Class {name = Str; age = Nat!}
Person!.
    new(name: Str, age: Nat): Person! = Self {name = name; age = !age}
    greet! ref self = print! "Hello, my name is \{self::name}. I am \{self::age}."
    inc_age! ref! self = self::age.update! old -> old + 1

p = Person!.new "Alice", 20
p.greet!() # Hello, my name is Alice. I am 20.
p.inc_age!()
p.greet!() # Hello, my name is Alice. I am 21.
```

To be precise, a type whose base type is a mutable type, or a composite type containing mutable types, must have a `!` at the end of the type name. Types without `!` can exist in the same namespace and are treated as separate types.
In the example above, the `age` attribute is mutable and the `name` attribute is immutable. If even one attribute is mutable, the whole is mutable.

Mutable types can define procedural methods that rewrite instances, but having procedural methods does not necessarily make them mutable. For example, `greet!` in the example above has a side effect, but of course does not rewrite the instance. Such a method takes `ref self`, while a method that rewrites the instance takes `ref! self`.

Destructive operations on mutable objects are primarily done via the `.update!` method. The `.update!` method is a higher-order procedure that updates `self` by applying the function `f`.

```python
i = !1
i.update! old -> old + 1
assert i == 2
```

The `.set!` method simply discards the old content and replaces it with the new value. `x.set! v` is the same as `x.update! _ -> v`.

```python
i = !1
i.set! 2
assert i == 2
```

The `.freeze_map` method operates on the content as an immutable object, and returns the result without changing the original.

> __Note__: `.freeze_map` is not implemented yet. Use a copy instead.

```python,checker_ignore
a = ![1, 2, 3]
x = a.freeze_map (a: [Nat; 3]) -> a + [4]
```

```python
a = ![1, 2, 3]
x = a.copy() + [4]
assert x == [1, 2, 3, 4]
assert a == [1, 2, 3]
```

In a polymorphic immutable type the type argument `T` of the type is implicitly assumed to be immutable.

```python
Box|T: Type| = Class {.value = T}
Box!|T: Type| = Class {.value = T}
```

In the standard library, mutable `(...)!` types are often based on immutable `(...)` types. However, `T!` and `T` types have no special linguistic relationship, and may not be constructed as such [<sup id="f1">1</sup>](#1) .

From the above explanation, mutable types include not only those that are themselves mutable, but also those whose internal types are mutable.
Types such as `{x = Int!}` and `[Int!; 3]` are internal mutable types where the object inside is mutable and the instance itself is not mutable.

## Mutable types and subtyping

`Nat` is a subtype of `Int`, but a `Nat!` cannot be lent as an `Int!`: a negative number could be written through the `Int!`, and the owner would be left with a `Nat!` that holds it. Likewise, a `List!(Nat, _)` cannot be lent as a `List!(Obj, _)`.

```python,compile_fail
neg!(ref! x: Int!) = x.set! -1

n = !1
neg! n # TypeError: `n` is a `Nat!`
```

```python
neg!(ref! x: Int!) = x.set! -1

m as Int! = !1
neg! m # OK
assert m == -1
```

An object that is moved can be widened, because nobody can use it as the old type anymore.

```python
neg!(x: Int!) =
    x.set! -1
    x

assert neg!(!1) == -1
```

The same goes for the value a subroutine returns, as long as it belongs to the subroutine: `f(n: Nat!): Int! = n` is allowed, but returning `self.n`, a `ref!` parameter or an outer variable as a wider type is an error.

A value that may be a mutable object is moved in the same way when it is widened: once a variable `n` of type `Nat! or NoneType` was passed as an `Int! or NoneType`, `n` cannot be used anymore. A function can be widened too, and used again afterwards. When a `() -> Nat!` is passed as a `() -> Int!`, each object it returns is converted.

## Cell! T

Mutable types are already available for `Int` and arrays, but how can we create mutable types for general immutable types? For example, in the case of `{x = Int; y = Int}`, corresponding mutable type is `{x = Int!; y = Int!}`, etc. But how did `Int!` made from `Int`?

Erg provides `Cell!` type for such cases.
This type is like a box for storing immutable types. This corresponds to what is called a reference (ref) in ML and other languages. The content is read with `.get()` and replaced with `.set!`.

```python
x as Cell!(Int or Str) = Cell!(1)
print! x.get() # 1
x.set! "a"
print! x.get() # a
```

`Cell! T` is not a subtype of `T`, so the methods of `T` have to be called on `x.get()`.
In contrast, the mutable types provided for particular classes, such as `Int!`, are subtypes of the immutable ones. An object of type `Int!` can use all the methods of type `Int`.

```python
i = !1
assert i == 1
assert i + 1 == 2
assert i.succ() == 2
```

---

<span id="1" style="font-size:x-small"><sup>1</sup> It is intentional that `T!` and `T` types have no special linguistic relationship. It's a design. If there is a relationship, for example, if the `T`/`T!` type exists in the namespace, it will not be possible to introduce the `T!`/`T` type from another module. Also, the mutable type is not uniquely defined for the immutable type. Given the definition `T = (U, V)`, the possible variable subtypes of `T!` are `(U!, V)` and `(U, V!)`. [↩](#f1)</span>

<p align='center'>
    <a href='./17_type_casting.md'>Previous</a> | <a href='./19_bound.md'>Next</a>
</p>
