# Variance

Erg can subtype polymorphic types, but there are some caveats.

First, consider the inclusion relation of ordinary polymorphic types. In general, there is a container `K` and a type `A, B` to which it assigns, and when `A < B`, `K A < K B`.
For example, `Option Int < Option Object`. Therefore, methods defined in `Option Object` can also be used in `Option Int`.

Consider the typical polymorphic type `List!(T)`.
Note that this time we don't care about the number of elements, so the length is omitted.
Now, the `List!(T)` type has methods called `.push!` and `.pop!`, which mean adding and removing elements, respectively. Here is the type:

* `List!(T).push!: (self, T) => NoneType`
* `List!(T).pop!: (self) => T`

As can be intuitively understood,

* `List!(Object).push!(s)` is OK when `s: Str` (just upcast `Str` to `Object`)
* When `o: Object`, `List!(Str).push!(o)` is NG
* `List!(Object).pop!()` cannot be used as `Str`
* `List!(Str).pop!()` can be used as `Object`

is. In terms of the type system, this is

* `((self, Object) => NoneType) < ((self, Str) => NoneType)`
* `(() => Str) < (() => Object)`

```python
objs as List!(Obj, _) = ![]
objs.push! "a"

strs as List!(Str, _) = !["a"]
o: Obj = strs[0]
```

```python,compile_fail
objs as List!(Obj, _) = !["a"]
s: Str = objs[0] # TypeError
```

The former may seem strange. Even though `Str < Object`, the inclusion relation is reversed in the function that takes it as an argument.
In type theory, such a relation (the type relation of `.push!`) is called contravariant, and vice versa, the type relation of `.pop!` is called covariant.
In other words, function types are contravariant with respect to their argument types and covariant with respect to their return types.
It sounds complicated, but as we saw earlier, it's a reasonable rule if you apply it to an actual example.
If you still don't quite get it, consider the following.

One of Erg's design principles is "large input types, small output types". This is precisely the case for function mutability.
Looking at the rules above, the larger the input type, the smaller the overall type.
This is because general-purpose functions are clearly rarer than special-purpose functions.
And the smaller the output type, the smaller the whole.

As a result, the above policy is equivalent to saying "minimize the type of the function".

## Non-variance

Erg has another modification. It is non-variance.
This is a modification that built-in types such as `SharedCell! T!` have.
This means that for two types `T!`, `U!`, even if there is an inclusion relation, you cannot cast between `SharedCell! T!` and `SharedCell! U!`.

This is because `SharedCell! T!` is a shared reference. See [shared references](shared.md) for details.

## Variance specification of type variables

A universal type variable can specify its upper and lower bounds.

```python
f|A <: Int|(x: A): A = x
g|B :> Int|(x: B): B = x

assert f(1) == 1
assert g(1) == 1
```

In the type variable list, the __variance specification__ of the type variable is performed. In the above specification, the type variable `A` is declared to be any subclass of type `Int` and the type variable `B` is declared to be any superclass of type `Int`.
In this case, `Int` is also called the upper type for `A` and the lower type for `B`.

The specifications can also overlap.

```python
# Nat <: A <: Int
f|A :> Nat, A <: Int|(x: A): A = x
```

Here is an example of code that uses a variance specification.

```python
show|S <: Show| s: S = log s

Stack|T: Type| = Class {.elems = List(T)}
Stack(T).
    push|U <: T|(self, x: U): Stack(T) = Stack.new {.elems = [x] + self.elems}
    # the type to which the stack is upcast is passed as `u`
    upcast|U :> T|(self, u: {U}): Stack(U) = Stack.new {.elems = self.elems}

ints = Stack.new {.elems = [1, 2]}
objs: Stack(Obj) = ints.upcast Obj
assert len(objs.push("a").elems) == 3
```

## Variance in detail

The `Stack T` example is tricky, so let's go into a little more detail.
To understand the code above, you need to know about variance of polymorphic types. We need three facts:

* Immutable containers, such as `List T`, are covariant with `T` (`List U > List T` when `U > T`)
* The function `T -> U` is contravariant with respect to the argument type `T` (`(S -> U) < (T -> U)` when `S > T`)
* Function `T -> U` is covariant with return type `U` (`(T -> U) > (T -> S)` when `U > S`)

For example, `List Int` can be upcast to `List Object` and `Obj -> Obj` can be upcast to `Int -> Obj`.

```python
f(l: List(Int)): List(Obj) = l
g(h: Obj -> Obj): (Int -> Obj) = h
```

```python,compile_fail
g(h: Int -> Obj): (Obj -> Obj) = h # TypeError
```

The element `x` that is pushed is put in the `List(T)` of the new `Stack T`, so its type `U` has to be a subclass of `T` (when `T` is `Int`, such as `Nat`). That is why `U <: T` is specified for `.push`. An object that does not satisfy the constraint cannot be pushed.

```python,compile_fail
Stack|T: Type| = Class {.elems = List(T)}
Stack(T).
    push|U <: T|(self, x: U): Stack(T) = Stack.new {.elems = [x] + self.elems}

ints = Stack.new {.elems = [1, 2]}
ints.push "a" # TypeError
```

Similarly, the elements of `Stack T` can be used as those of `Stack U` if `U` is a superclass of `T`, so `U :> T` is specified for `.upcast`. The upcast in the opposite direction, e.g. from `Stack Object` to `Stack Int`, is prohibited.

If the specifications were the other way round, i.e. `U :> T` for `.push` and `U <: T` for `.upcast`, the values would fit only when `U == T`. So such a designation doesn't make much sense.

Note that the Erg compiler doesn't understand the semantics of methods. The compiler simply infers and derives type relationships mechanically according to how variables and type variables are used.

## Appendix: Variance of user-defined types

User-defined types are non-variant by default.

```python,compile_fail
K|T: Type| = Class {.value = T}

f(k: K(Str)): K(Obj) = k # TypeError
```

The variance can be specified with the `Input/Output` marker traits.
If you specify `Input(T)`, the type is contravariant with respect to `T`.
If you specify `Output(T)`, the type is covariant with respect to `T`.

> __Note__: This is only possible in declaration files (`.d.er`) for now.

```python,checker_ignore
InputStream|T: Type| = Class ..., Impl := Input(T)
# A stream that accepts Objects can also be considered to accept Strs
assert InputStream(Str) > InputStream(Obj)

OutputStream|T: Type| = Class ..., Impl := Output(T)
# A stream that outputs a Str can also be considered to output an Object
assert OutputStream(Str) < OutputStream(Obj)
```
