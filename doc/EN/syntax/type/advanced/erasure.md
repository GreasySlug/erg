# Type erasure

Type erasure is the process of setting a type argument to `_` and deliberately discarding its information. Type erasure is a feature of many polymorphic languages, but in the context of Erg's syntax, it is more accurate to call it type argument erasure.

The most common example of a type that has been type-erased is `[T; _]`. Lists are not always known their length at compile-time. For example, `sys.argv`, which refers to command line arguments, is of type `[Str; _]`. Since Erg's compiler has no way of knowing the length of command line arguments, information about their length must be given up.
However, a type that has been type-erased becomes a supertype of a type that has not been (e.g. `[T; N] <: [T; _]`), so it can accept more objects.
Objects of type `[T; N]` can of course use methods of type `[T; _]`, but the `N` information is erased after use. If the length remains the same, it can be indicated by using `[T; N]` in the signature.

```python
# Functions that are guaranteed to not change the length of the list
same_len|T: Type, N: Nat|(l: [T; N]): [T; N] = l
# functions that are not (e.g. filter)
evens(l: [Int; _]): [Int; _] = list filter x -> x % 2 == 0, l

_: [Int; 3] = same_len [1, 2, 3]
assert evens([1, 2, 3, 4]) == [2, 4]
```

If you use `_` in the type specification of a variable itself, the type is inferred, and that of a parameter is `Obj`.
For non-type type arguments (Int, Bool, etc.), the parameter with `_` will be undefined.

```python
i: _ = 1
assert i + 1 == 2
_: [_; _] = [1, 2]
```

Type erasure is not the same as omitting a type specification. Once the type argument information has been erased, it will not be returned unless you assert it again.

```python
implicit = (1..5).iter().map(i -> i * 2).to_list()
explicit: List(Nat) = implicit
```

In Rust, this corresponds to the following code.

```rust
let partial = (1..6).iter().map(|i| i * 2).collect::<Vec<_>>();
```

In Erg, the collection to make is selected by the function to call, such as `list` or `set`. Higher-order kind polymorphism is to generalize it.

> __Note__: `.collect` is not implemented yet.

```python,checker_ignore
# collect is a higher-order Kind method that takes Kind
hk = (1..5).iter().map(i -> i * 2).collect(List)
hk: List(Int)
```
