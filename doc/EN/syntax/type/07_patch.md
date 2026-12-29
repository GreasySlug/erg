# Patch

Erg does not allow modification of existing types and classes.
This means, it is not possible to define additional methods in a class, nor to perform specialization (a language feature that monomorphizes a polymorphically declared type and defines a dedicated method, as in C++).
However, there are many situations where you may want to add feature to an existing type or class, and there is a function called "patching" that allows you to do this.

```python
StrReverse = Patch Str
StrReverse.
    reverse self = "".join(reversed(self))

assert "abc".reverse() == "cba"
```

The name of the patch should be a straightforward description of the primary functionality to be added.
This way, objects of the type being patched (`Str`) can use the methods of the patch (`StrReverse`).
`Str` itself has no method `.reverse`; it is `StrReverse` that adds it.

However, patch methods have lower precedence than methods of the nominal type (class/trait) and cannot override methods of existing types.
Such a method of a patch can be called only through the patch.

```python
StrangeInt = Patch Int
StrangeInt.
    __add__ self, other: Int = self - other

assert 3 + 1 == 4 # not overridden
assert StrangeInt.__add__(3, 1) == 2
```

If you want to override, you must inherit from the class.
However, it is basically recommended not to override and to define a method with a different name.
Overriding is not very easy to do because of some safety restrictions.

```python
StrangeInt = Inherit Int
StrangeInt.
    # Overriding methods must be given Override decorators.
    @Override
    __add__ self, other: Int = self - other

assert StrangeInt.new(3) + 1 == 2
```

Without the decorator it is an error.

```python,compile_fail
StrangeInt = Inherit Int
StrangeInt.
    __add__ self, other: Int = self - other # NameError: __add__ is already defined
```

## Selecting Patches

Patches can be defined for a single type, and can be grouped together.

```python
# foo.er

.StrReverse = Patch Str
.StrReverse.
    reverse self = "".join(reversed(self))
.StrMultiReplace = Patch Str
.StrMultiReplace.
    multi_replace self, targets: {Str: Str} =
        "".join([targets.get(c, c) | c <- self])
.StrToKebabCase = Patch Str
.StrToKebabCase.
    to_kebab_case self = self.lower().replace(" ", "-")
```

A patch has to be imported by its name to use its methods as methods.

```python,checker_ignore
{StrReverse; StrMultiReplace; StrToKebabCase} = import "foo"

assert "abc".reverse() == "cba"
assert "abc".multi_replace({"a": "A", "b": "B"}) == "ABc"
assert "to kebab case".to_kebab_case() == "to-kebab-case"
```

Patches can also be put together into one with `and`.

> __Note__: This is not implemented yet.

```python,checker_ignore
.StrBoosterPack = .StrReverse and .StrMultiReplace and .StrToKebabCase
```

If multiple patches are defined, some of them may result in duplicate implementations.

```python,compile_fail
# foo.er

.StrReverse = Patch Str
.StrReverse.
    reverse self = "".join(reversed(self))
# another implementation
.StrReverseMk2 = Patch Str
.StrReverseMk2.
    reverse self = "".join(reversed(list(self)))

"hello".reverse() # TypeError: reverse of Str is ambiguous: the patches StrReverse, StrReverseMk2 all define it
```

In such a case, you can make it unique by using the __related function__ form instead of the method form.

```python
StrReverse = Patch Str
StrReverse.
    reverse self = "".join(reversed(self))
StrReverseMk2 = Patch Str
StrReverseMk2.
    reverse self = "".join(reversed(list(self)))

assert StrReverseMk2.reverse("hello") == "olleh"
```

You can also make it unique by selectively importing.

```python,checker_ignore
{StrReverseMk2;} = import "foo"

assert "hello".reverse() == "olleh"
```

## Glue Patch

Patches can also relate types to each other. The `StrReverse` patch below relates `Str` and `Reverse`.
Such a patch is called a __glue patch__.
Because `Str` is a built-in type, a glue patch is necessary for users to retrofit traits.

```python
Reverse = Trait {
    .reverse = (self: Self) -> Self
}

StrReverse = Patch Str, Impl := Reverse
StrReverse.
    reverse self = "".join(reversed(self))

assert "abc".reverse() == "cba"
# `Str` can be used where a `Reverse` is expected
_: Reverse = "abc"
```

Define only one glue patch per type/trait pair.
If multiple glue patches are "visible" at the same time, it is not possible to uniquely determine which implementation to choose, and calling the method is an error.
However, you can swap patches when moving to another scope (module).

A public glue patch is also in effect in the modules that import its module: no name is needed to use it.

```python,checker_ignore
# rev.er
.Reverse = Trait {.rev = (self: Self) -> Str}
.StrReverse = Patch Str, Impl := .Reverse
.StrReverse.
    rev self = "".join(reversed(self))
.rev_of|T <: .Reverse| x: T = x.rev()

# main.er
rev = import "rev"
assert rev.rev_of("abc") == "cba"
assert "abc".rev() == "cba"
```

A class and its subclass can each have a glue patch for the same trait. The patch of the subclass is more specific, so it is the one chosen for the instances of the subclass.

```python
Reverse = Trait {.rev = (self: Self) -> Str}

@Inheritable
Name = Class {.text = Str}
NameReverse = Patch Name, Impl := Reverse
NameReverse.
    rev self = "".join(reversed(self.text))

Nickname = Inherit Name
NicknameReverse = Patch Nickname, Impl := Reverse
NicknameReverse.
    rev self = "~" + "".join(reversed(self.text))

assert Name.new({.text = "abc"}).rev() == "cba"
assert Nickname.new({.text = "abc"}).rev() == "~cba"
```

## Appendix: Relationship to Rust's Trait

Erg patches are the equivalent of Rust's (retrofitted) `impl` blocks.

```rust
// Rust
trait Reverse {
    fn reverse(self) -> Self;
}

impl Reverse for String {
    fn reverse(self) -> Self {
        self.chars().rev().collect()
    }
}
```

You could say that Rust's traits are features of Erg's traits and patches. This makes Rust's traits sound more convenient, but that is not necessarily the case.

```python
# Erg
Reverse = Trait {
    .reverse = (self: Self) -> Self
}

StrReverse = Patch Str, Impl := Reverse
StrReverse.
    reverse self = "".join(reversed(self))
```

Because the `impl` block is objectized as a patch in Erg, selective inclusion is possible when importing from other modules. As a side-effect, it also allows implementation of external traits to external structures.
Also, syntaxes such as `dyn trait` and `impl trait` are no longer required by the structure type.

```python
# Erg
Reverse = Trait {.rev = (self: Self) -> Str}
StrReverse = Patch Str, Impl := Reverse
StrReverse.
    rev self = "".join(reversed(self))
IntReverse = Patch Int, Impl := Reverse
IntReverse.
    rev self = "".join(reversed(str(self)))

rev_all(xs: [Reverse; _]) = [x.rev() | x <- xs]
assert rev_all([123, "hello"]) == ["321", "olleh"]

pairs|T|(i: Iterable T): Iterator((T, T)) = map x -> (x, x), i
assert list(pairs([1, 2])) == [(1, 1), (2, 2)]
```

```rust
// Rust
fn rev_all(xs: &[Box<dyn Reverse>]) -> Vec<String> {
    xs.iter().map(|x| x.rev()).collect()
}

fn pairs<T: Clone>(i: impl IntoIterator<Item = T>) -> impl Iterator<Item = (T, T)> {
    i.into_iter().map(|x| (x.clone(), x))
}
```

## For-All Patch

A patch can be defined not only for one specific type, but also for "function types in general" and so on.
In this case, the term to which the degree of freedom is to be given is given as an argument (in the case below, `T: Type`). A patch defined in this way is called a for-all patch.
As you can see, a for-all patch is precisely a function that returns a patch, but it can also be considered a patch in its own right.

> __Note__: This is not implemented yet. The type to patch has to be a concrete one.

```python,checker_ignore
FnType T: Type = Patch(T -> T)
FnType(T).
    type = T

assert (Int -> Int).type == Int
```

## Structural Patch

In addition, patches can be defined for any type that satisfies a certain structure.
However, this has a lower priority than nominal patches and class methods.

Careful design should be used when defining structural patches, as some properties are lost by extension, such as the following.

```python
Norm = Patch Structural {.x = Int; .y = Int}
Norm.
    norm self = self.x**2 + self.y**2

Point2D = Class {.x = Int; .y = Int}
assert Point2D.new({.x = 1; .y = 2}).norm() == 5

# `Point3D` has `.x` and `.y` too, so the patch applies to it, but it knows nothing about `.z`
Point3D = Class {.x = Int; .y = Int; .z = Int}
assert Point3D.new({.x = 1; .y = 2; .z = 3}).norm() == 5 # should have been 14
```

In this case the patch should not have been `Structural`. A patch for `Point2D` would not be applied to `Point3D`.

<p align='center'>
    <a href='./06_nst_vs_sst.md'>Previous</a> | <a href='./08_value.md'>Next</a>
</p>
