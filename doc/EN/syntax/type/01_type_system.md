# Erg's Type System

The following is a brief description of Erg's type system. Details are explained in other sections.

## How to define

One of the unique features of Erg is that there is not much difference in syntax between (normal) variable, function (subroutine), and type (Kind) definitions. All are defined according to the syntax of normal variable and function definitions.

```python
f i: Int = i + 1
print! f # <function f>
assert f(1) == 2

T(I: Int) = {I}
print! T # <function T>
one: T(1) = 1

D = Class {private = Int; .public = Int}
print! D # <class 'D'>
o1 = {private = 1; .public = 2} # o1 is an object that does not belong to any class
o2 = D.new {private = 1; .public = 2} # o2 is an instance of D
```

```python,compile_fail
f i: Int = i + 1
f.
    method self = 1 # MethodError: cannot define methods for f
```

```python,compile_fail
D = Class {private = Int; .public = Int}
o2 = D.new {.public = 2} # TypeError: the type of D.new (the 1st argument) is mismatched (missing: ::private: Int)
```

## Classification

All objects in Erg are strongly typed.
The top-level type is `{=}`, which implements `__repr__`, `__hash__`, `clone`, etc. (not required methods, and these attributes cannot be overridden).
Erg's type system incorporates structural subtyping (SST). The types typed by this system are called Structural types.
There are three major types of structural types: Attributive (attribute type), Refinement (refinement type), and Algebraic (algebraic type).

|           | Record      | Enum       | Interval       | Union       | Intersection | Diff         |
| --------- | ----------- | ---------- | -------------- | ----------- | ------------ | ------------ |
| kind      | Attributive | Refinement | Refinement     | Algebraic   | Algebraic    | Algebraic    |
| generator | record      | set        | range operator | or operator | and operator | not operator |

Nominal subtyping (NST) can also be used, and the conversion of an SST type to an NST type is called nominalization of the type. The resulting type is called a nominal type.
In Erg, the nominal types are classes and traits. When we simply say class/trait, we often mean record class/trait.

|     | Type           | Abstraction      | Subtyping procedure |
| --- | -------------- | ---------------- | ------------------- |
| NST | NominalType    | Trait            | Inheritance         |
| SST | StructuralType | Structural Trait | (Implicit)          |

The type for the entire nominal type (`NominalType`) and the type for the entire structural type (`StructuralType`) are subtypes of the type for the entire type (`Type`).

Erg can pass arguments (type arguments) to the type definition. An `Option`, `List`, etc. with type arguments are called a polynomial kind. These are not themselves types, but they become types by applying arguments. Types such as `Int`, `Str`, etc., which have no arguments, are called simple types (scalar types).

A type can be regarded as a set, and there is an inclusion relation. For example, `Num` contains `Add`, `Sub`, etc., and `Int` contains `Nat`.
The upper class of all classes is `Object == Class {:}` and the lower class of all types is `Never == Class {}`. This is described below.

## Types

A type like `List T` can be regarded as a function of type `Type -> Type` that takes type `T` as an argument and returns type `List T` (also called Kind in type theory). Types like `List T` are specifically called polymorphic types, and `List` itself is called unary Kind.

The type of a function whose argument and return types are known is denoted as `(T, U) -> V`. If you want to specify an entire two-argument function of the same type, you can use `|T| (T, T) -> T`, and if you want to specify an entire N-argument function, you can use `Func N`. However, the `Func N` type has no information about the number of arguments or their types, so all return values are of type `Obj` when called.

The `Proc` type is denoted as `() => Int` and so on. Also, the name of the `Proc` type instance must end with `!` at the end.

A `Method` type is a function/procedure whose first argument is the object `self` to which it belongs (by reference). For dependent types, you can also specify the type of yourself after the method is applied. This is `T!(!N)` type and `T!(N ~> N-1). () => Int` and so on.

Erg's array (List) is what Python calls a list. `[Int; 3]` is an array class that contains three objects of type `Int`.

> __Note__: `(Type; N)` is both a type and a value, so it can be used like this.
>
> ```python
> Types = (Int, Str, Bool)
>
> for! Types, T =>
>     print! T # prints the classes Int, Str and Bool
> a: Types = (1, "aaa", True)
> ```

```python
lpop|T|(l: [T; _]): (T, [T; _]) =
    [first, *rest] = l
    (first, rest)

assert lpop([1, 2, 3]) == (1, [2, 3])
```

With the length as a type argument, the type of the result can be stated exactly.

> __Note__: This is not implemented yet. Neither is a pattern in which other elements follow `*l`.

```python,checker_ignore
pop|T, N|(l: [T; N]): ([T; N-1], T) =
    [*l, last] = l
    (l, last)

lpop|T, N|(l: [T; N]): (T, [T; N-1]) =
    [first, *l] = l
    (first, l)
```

A type ends with `!` can be rewritten internal structure. For example, the `[T; N]!` class is a dynamic array.
To create an object of type `T!` from an object of type `T`, use the unary operator `!`.

```python
i: Int! = !1
i.update! i -> i + 1
assert i == 2
mut_arr = ![1, 2, 3]
mut_arr.push! 4
assert mut_arr == [1, 2, 3, 4]
```

```python,compile_fail
arr = [1, 2, 3]
arr.push! 4 # TypeError: cannot determine the type of attribute .push!
```

## Type Definitions

Types are defined as follows.

```python
Point2D = {.x = Int; .y = Int}
```

Note that if `.` is omitted from a variable, it becomes a private variable used within the type. However, this is also a required attribute.
Since types are also objects, there are attributes on the types themselves. Such attributes are called type attributes. In the case of a class, they are also called class attributes.

## Data type

As mentioned earlier, a "type" in Erg roughly means a set of objects.

The following is a definition of the `Add` type, which requires `+` (the middle operator). `R, O` are the so-called type parameters, which can be a true type (class) such as `Int` or `Str`. In other languages, type parameters are given a special notation (generics, templates, etc.), but in Erg they can be defined just like normal parameters.
Type parameters can also be used for types other than type objects. For example, the array type `[Int; 3]` is a syntax sugar for `List Int, 3`. If the type implementations overlap, the user must explicitly choose one.

```python
# `Add` is already defined, so another name is used here
MyAdd R = Trait {
    .Output = Type;
    .`_+_` = (self: Self, other: R) -> .Output
}
```

.`_+_` is an abbreviation for Add.`_+_`. The prefix operator .`+_` is a method of type `Num`.

```python
MyNum R = Add(R) and Sub(R) and Mul(R)

NumImpl = Patch Num
NumImpl.
    ident(self) = self
assert 1.ident() == 1
```

Polymorphic types can be treated like functions. They can be monomorphic by specifying them as `Mul Int, Str`, etc. (in many cases, they are inferred with real arguments without specifying them).

```python
assert 1 + 1 == 2
assert `_+_`(1, 1) == 2
assert Nat.`_+_`(1, 1) == 2
assert Int.`_+_`(1, 1) == 2
```

The four lines return the same result (to be exact, the bottom one returns `Int`), but it is common to use the top one.
`1` can also be used where a `Ratio` is required. This is because `Int <: Ratio`.
But this is not cast.

```python,compile_fail
i = 2
if i, do: # TypeError: the type of if::cond (the 1st argument) is mismatched
    log "a"
```

This is because `Bool <: Int` (`True == 1`, `False == 0`). Casts to subtypes generally require validation.

## Type Inference System

Erg uses static duck typing, so there is little need to explicitly specify the type.

```python
f x, y = x + y
assert f(1, 2) == 3
assert f("a", "b") == "ab"
```

In the case of the code above, the type with `+`, i.e., `Add` is automatically inferred; Erg first infers the smallest type. If `f 0, 1`, it will infer `f x: {0}, y: {1}`, if `n: Nat; f n, 1`, it will infer `f x: Nat, y: {1}`. After minimization, the type is increased until an implementation is found. In the case of `{0}, {1}`, `Nat` is monomorphic to `Nat` since `Nat` is the smallest type with a `+` implementation.
If `{0}, {-1}`, it is monomorphic to `Int` since it does not match `Nat`. If there is no relationship between subtypes and supertypes, the one with the lowest concentration (number of instances) (or even fewer arguments in the case of polymorphic types) is tried first.
`{0}` and `{1}` are enumerated types that are partial types such as `Int` and `Nat`.
Enumerated types, for example, can be given names and request/implementation methods. In namespaces that have access to that type, objects that satisfy the request can use the implementation method.

```python
Binary = Patch {0, 1}
Binary.
    # self contains an instance. In this example, either 0 or 1.
    is_zero(self) = match self:
        0 -> True
        1 -> False # You can also use _ -> False
    to_bool(self) = match self:
        0 -> False
        1 -> True

assert 0.is_zero()
assert 1.to_bool()
```

Thereafter, the code `0.to_bool()` is possible (although `0 as Bool == False` is defined built-in).
If you want to rewrite `self`, the type has to be mutable and `!` must be added to the method name.
Here is an example of a type that can actually rewrite `self`.

```python
Switch = Patch Int!
Switch.
    switch! ref! self = self.update! i -> 1 - i

b: Int! = !1
b.switch!()
print! b # => 0
```

## Structure type (anonymous type)

```python
Binary = {0, 1}
```

`Binary` in the above code is a type whose elements are `0` and `1`. It is also a subtype of the `Int` type, which has both `0` and `1`.
An object like `{}` is itself a type and can be used with or without assignment to a variable as above.
Such types are called structural types. When we want to emphasize its use as the latter in contrast to a class (named type), it is also called an unnamed type. A structural type such as `{0, 1}` is called an enumerated type, and there are also interval types, record types, and so on.

### Type Identity

A combination of types that may not be compatible with each other cannot be specified.
For example, `Int` and `Str` are both `Add`, but `Int` and `Str` cannot be added.

```python,compile_fail
# TypeError: cannot add Int and Str
add l: Int or Str, r: Int or Str = l + r
```

Also, the types `A` and `B` below are not considered the same type. However, the type `O` is considered to match.

```python,checker_ignore
... |R1, R2, O, A <: Add(R1, O), B <: Add(R2, O)|
```

<p align='center'>
    Previous | <a href='./02_basic.md'>Next</a>
</p>
