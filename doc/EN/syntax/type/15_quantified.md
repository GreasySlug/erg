# Type Variable, quantified type

A type variable is a variable used, for example, to specify the type of subroutine arguments, and its type is arbitrary (not monomorphic).
First, as motivation for introducing type variables, consider the `id` function, which returns input as is.

```python
id x: Int = x
```

The `id` function that returns the input as is is defined for the type `Int`, but this function can obviously be defined for any type.
Let's use `Obj` for the largest class.

```python
id x: Obj = x

i = id 1
s = id "foo"
b = id True
```

Sure, it now accepts arbitrary types, but there is one problem: the return type is expanded to `Obj`.
I would like to see the return type `Int` if the input is of type `Int`, and `Str` if it is of type `Str`.

```python,compile_fail
id x: Obj = x

id(1) + 1 # TypeError: cannot add `Obj` and `Int`
```

To ensure that the type of the input is the same as the type of the return value, use a __type variable__.
Type variables are declared in `||`(type variable list).

```python
id|T: Type| x: T = x
assert id(1) == 1
assert id("foo") == "foo"
assert id(True) == True
```

This is called the __universal quantification (universalization)__ of the function. There are minor differences, but it corresponds to the function called generics in other languages. A universalized function is called a __polymorphic function__.
Defining a polymorphic function is like defining a function of the same form for all types (Erg prohibits overloading, so the code below cannot really be written).

```python,checker_ignore
id|T: Type| x: T = x
# pseudo code
id x: Int = x
id x: Str = x
id x: Bool = x
id x: Ratio = x
id x: NoneType = x
...
```

Also, the type variable `T` can be inferred to be of type `Type` since it is used in the type specification. So `|T: Type|` can simply be abbreviated to `|T|`.
You can also omit `|T, N| foo: [T; N]` if it can be inferred to be other than a type object (`T: Type, N: Nat`).

You can also provide constraints if the type is too large for an arbitrary type.
Constraints also have advantages, for example, a subtype specification allows certain methods to be used.

```python
# T <: Add(T)
# => T is a subtype of Add(T)
# => can do addition with another T
add|T <: Add(T)| l: T, r: T = l + r

assert add(1, 2) == 3
assert add("a", "b") == "ab"
```

In this example, `T` is required to be a subtype of `Add(T)`, and the actual types of `l` and `r` to be assigned must be the same.
In this case, `T` is satisfied by `Int`, `Ratio`, etc. The addition of `Int` and `Str`, for example, is not defined and is therefore rejected.

```python,compile_fail
add|T <: Add(T)| l: T, r: T = l + r

add 1, "a" # TypeError
```

You can also use a type variable in the constraint of another one. `X.Output` is the type of the result of the addition.

```python
f|Y: Type, X <: Add(Y)|(x: X, y: Y): X.Output = x + y

assert f(1, 2) == 3
```

If the annotation list is long, you may want to pre-declare it.

```python
f: |Y: Type, X <: Add(Y)| (X, Y) -> X.Output
f x, y = x + y

assert f(1, 2) == 3
```

```python
# T is Int or Str
f|T: {Int, Str}|(x: T, _: T): T = x

_: Int = f 1, 2
_: Str = f "a", "b"
```

```python,compile_fail
f|T: {Int, Str}|(x: T, _: T): T = x

_ = f None, None # TypeError
```

Unlike many languages with generics, all declared type variables must be used either in the parameter list (the `x: T, _: T` part) or in the arguments of other type variables.
This is a requirement from Erg's language design that all type variables are inferrable from real arguments.
So information that cannot be inferred, such as the return type, is passed from real arguments; Erg allows types to be passed from real arguments.

```python
# the type passed as `t` decides the return type
empty|T: Type|(t: {T}): List(T, 0) = []

_: List(Int, 0) = empty Int
_: List(Str, 0) = empty Str
```

A kind such as `List` could be passed in the same way.

> __Note__: `.collect` is not implemented yet.

```python,checker_ignore
Iterator T = Trait {
    .collect = |K: Type -> Type|(self: Self, {K}) -> K(T)
    ...
}

it = [1, 2, 3].iter().map i -> i + 1
it.collect(List) # [2, 3, 4]
```

Type variables can only be declared in `||`. However, once declared, they can be used in type specifications anywhere until they exit scope.

```python
f|X|(x: X): X =
    y: X = x
    y

assert f(1) == 1
```

You can also explicitly monophasize at the time of use as follows

```python
id|T: Type| x: T = x
f: Int -> Int = id|Int|
assert f(1) == 1
```

In that case, the specified type takes precedence over the type of the actual argument (failure to match will result in a type error that the type of the actual argument is wrong).
That is, if the actual object passed belongs to a subtype of the specified type, it is treated as an object of the specified type; otherwise, a compile error will result.

```python
id|T: Type| x: T = x

assert id|Int|(1) == 1
one: Ratio = id|Ratio|(1)
# You can also use keyword arguments
assert id|T: Int|(1) == 1
```

```python,compile_fail
id|T: Type| x: T = x

id|Int|("str") # TypeError: expected: Int, but found: Str
```

This syntax can be used in comprehensions as well. Enclose it in `()` to make it easier to read.

```python
id|T: Type| x: T = x

assert {(id|Int| x) | x <- 1..3} == {1, 2, 3}
```

A type variable cannot be declared with the same name as a constant that already exists in the scope. This is because all type variables are constants.

```python,compile_fail
N = 1
# ↓ invalid type variable, already exists
K|N: Nat| = Class() # AssignError: variable N cannot be assigned more than once
```

## Type arguments in method definitions

Type arguments on the left-hand side are treated as bound variables by default.

```python
K|T: Type| = Class {.value = T}
K(T).
    get(self): T = self.value

assert K.new({.value = 1}).get() == 1
```

Another name can be used for the type variable, but it is less confusing to use that of the definition.

```python
K|T: Type| = Class {.value = T}
K(U).
    get(self): U = self.value

assert K.new({.value = 1}).get() == 1
```

If a type is given instead of a type variable, the methods are defined only for that type argument.

```python
K|I: Int| = Class {.value = Int}
# defined for any I
K.
    name self = "K"
# defined only if I == 0
K(0).
    zero_name self = "K(0)"

k0: K(0) = K.new {.value = 1}
assert k0.name() == "K"
assert k0.zero_name() == "K(0)"

k1: K(1) = K.new {.value = 1}
assert k1.name() == "K"
```

```python,compile_fail
K|I: Int| = Class {.value = Int}
K(0).
    zero_name self = "K(0)"

k1: K(1) = K.new {.value = 1}
k1.zero_name() # TypeError: expected: K(0), but found: K(1)
```

You cannot have multiple definitions of a method with the same name, one for each type argument.

```python,compile_fail
K|I: Int| = Class {.value = Int}
K(0).
    name self = "zero"
K(1).
    name self = "one" # NameError: name is already defined
```

## For-all types

The `id` function defined in the previous section is a function that can be of any type. So what is the type of the `id` function itself?

```python
id|T: Type| x: T = x

f: (|T: Type|(T) -> T) = id
```

The type is `|T: Type|(T) -> T`. This is called a __closed universal quantified type/universal type__, which is `['a. ...]'` in ML, and `forall t. ...` in Haskell. Why the adjective "closed" is used is discussed below.

There is a restriction on the closed universal quantified type: only subroutine types can be made universal quantified, i.e., only subroutine types can be placed in the left clause. But this is sufficient, since subroutines are the most basic control structure in Erg, so when we say "I want to handle arbitrary X," i.e., I want a subroutine that can handle arbitrary X. So, the quantified type has the same meaning as the polymorphic function type. From now on, this type is basically called polymorphic function type.

Like anonymous functions, polymorphic types have arbitrary type variable names, but they all have the same value.

```python
id|T: Type| x: T = x

f: (|T: Type|(T) -> T) = id
g: (|U: Type|(U) -> U) = f
```

The equality is satisfied when there is an alpha equivalence, as in the lambda calculus. Since there are some restrictions on operations on types, equivalence determination is always possible (if we don't consider the stoppage property).

## Subtyping of Polymorphic Function Types

A polymorphic function type can be any function type. This means that there is a subtype relationship with any function type. Let's look at this relationship in detail.

A type in which the type variable is defined on the left-hand side and used on the right-hand side, such as `OpenFn T: Type = T -> T`, is called an __open universal type__.
In contrast, a type in which type variables are defined and used on the right-hand side, such as `ClosedFn = |T: Type| T -> T`, is called a __closed universal type__.

An open universal type is a supertype of all isomorphic "true" types. In contrast, a closed universal type is a subtype of all isomorphic true types.

```python,checker_ignore
(|T: Type| T -> T) < (Int -> Int) < (T -> T)
```

You may remember that closed ones are smaller/open ones are larger.
But why is this so? For a better understanding, let's consider an instance of each.

```python
# id: |T: Type| T -> T
id|T|(x: T): T = x

# iid: Int -> Int
iid(x: Int): Int = x

# return arbitrary function as is
id_arbitrary_fn|T|(f1: T -> T): (T -> T) = f1
_ = id_arbitrary_fn id
_ = id_arbitrary_fn iid

# return the polymorphic function as it is
id_poly_fn(f2: (|T|(T) -> T)): (|T|(T) -> T) = f2
_ = id_poly_fn id

# Return Int type function as is
id_int_fn(f3: Int -> Int): (Int -> Int) = f3
_ = id_int_fn id
_ = id_int_fn iid
```

> __Note__: Passing `iid` to `id_poly_fn` is a type error by these rules, but the current compiler does not report it.

Since `id`, which is of type `|T: Type| T -> T`, can be assigned to a parameter `f3` of type `Int -> Int`, we may consider `(|T| T -> T) < (Int -> Int)`.
Conversely, `iid`, which is of type `Int -> Int`, cannot be assigned to parameter `f2` of type `(|T| T -> T)`, but it can be assigned to parameter `f1` of type `T -> T`, so `(Int -> Int) < (T -> T)`.
Therefore, it is indeed `(|T| T -> T) < (Int -> Int) < (T -> T)`.

## Quantified Types and Dependent Types

What is the relationship between dependent types and quantified types (polymorphic function types) and what is the difference between them?
We can say that a dependent type is a type that takes arguments, and an quantified type is a type that gives arbitrariness to the arguments.

The important point is that there are no type arguments in the closed, polymorphic type itself. For example, the polymorphic function type `|T| T -> T` is a type that takes a polymorphic function __only__, and its definition is closed. You cannot define methods, etc. using its type argument `T`.

In Erg, the type itself is also a value, so types that take arguments, such as function types, will probably be dependent types. In other words, polymorphic function types are both a quantified type and a dependent type.

> __Note__: Patches for function types are not implemented yet.

```python,checker_ignore
PolyFn = Patch(|T| T -> T)
PolyFn.
    type self = T # NameError: cannot find 'T'
DepFn T = Patch(T -> T)
DepFn.
    type self =
        log "by DepFn"
        T

assert (Int -> Int).type() == Int # by DepFn
assert DepFn(Int).type() == Int # by DepFn
```

<p align='center'>
    <a href='./14_dependent.md'>Previous</a> | <a href='./16_subtyping.md'>Next</a>
</p>
