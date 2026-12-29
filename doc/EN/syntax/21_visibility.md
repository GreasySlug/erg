# Visibility

Erg variables have the concept of __visibility__.
All the variables we've seen so far are called __private variables__. This is an externally invisible variable.
For example, a private variable defined in the `foo` module cannot be referenced by another module.

```python
# foo.er
x = "this is an invisible variable"
```

```python,checker_ignore
# bar.er
foo = import "foo"
foo.x # VisibilityError: x is a private variable
```

On the other hand, there are also __public variables__, which can be referenced from the outside.
Public variables are defined with `.`.

```python
# foo.er
.x = "this is a visible variable"
```

```python,checker_ignore
# bar.er
foo = import "foo"
assert foo.x == "this is a visible variable"
```

You don't need to add anything to private variables, but you can also add `::` to indicate that they are private. It can also be `module::` if it is defined at the top level of a module. In a method, private attributes of the object are referred to as `self::x`.

```python
::x = "this is an invisible variable"
assert ::x == x
assert module::x == ::x
```

In the context of purely sequential execution, private variables are almost synonymous with local variables. It can be referenced from the inner scope.

```python
::x = "this is a private variable"
y =
    x + "!" # exactly module::x
```

By using `::`, you can distinguish variables with the same name within the scope.
Specify the scope of the variable you want to refer to on the left. Specify `module` for the top level.
If not specified, the innermost variable is referenced as usual.

```python
x = 0
assert x == 0
y =
    x = 1
    assert x == 1
    z =
        x = 2
        assert x == 2
        assert module::x == 0
        x
    z
assert y == 2
```

```python
x = 0
f = x ->
    log module::x, x
f 1 # 0 1
```

> __Note__: Specifying a scope other than `module`, such as `y::x`, or `self::x` for the scope of an anonymous subroutine, is not implemented yet.

```python,checker_ignore
x = 0
y =
    x = 1
    z =
        x = 2
        assert z::x == 2
        assert y::x == 1
        x
    z
```

`::` is also responsible for accessing private instance attributes.

```python
x = 0
C = Class {x = Int}
C.
    # Top-level x is referenced
    f1 self = x
    # instance attribute x is referenced
    f2 self = self::x

c = C.new {x = 1}
assert c.f1() == 0
assert c.f2() == 1
```

## Visibility in external modules

A class defined in one module can actually define methods from an external module.

> __Note__: This is not implemented yet. Currently the definition of the methods in `bar.er` is a `MethodError`. Use a [patch](./type/07_patch.md) as shown below.

```python
# foo.er
.Foo = Class()
```

```python,checker_ignore
# bar.er
{Foo;} = import "foo"

Foo::
    private self = None
Foo.
    public self = self::private()

.f() =
    foo = Foo.new()
    foo.public()
    foo::private() # VisibilityError
```

However, both of those methods are only available within that module.
Private methods defined externally are visible to methods of the `Foo` class only within the defining module.
Public methods are exposed outside the class, but not outside the module.

```python,checker_ignore
# baz.er
{Foo;} = import "foo"

foo = Foo.new()
foo.public() # AttributeError: 'Foo' has no attribute 'public' ('public' is defined in module 'bar')
```

Also, methods cannot be defined in the type to be re-exported.
This is to avoid confusion about methods being found or not found depending on the module they are imported from.

```python,checker_ignore
# bar.er
{.Foo;} = import "foo"

.Foo::
    private self = None # Error
.Foo.
    public self = self::private() # Error
```

If you want to do something like this, define a [patch](./type/07_patch.md).

```python,checker_ignore
# bar.er
{Foo;} = import "foo"

.FooImpl = Patch Foo
.FooImpl::
    private self = None
.FooImpl.
    public self = self::private()
```

```python,checker_ignore
# baz.er
{Foo;} = import "foo"
{FooImpl;} = import "bar"

foo = Foo.new()
foo.public()
```

## restricted public variables

Variable visibility is not limited to complete public/private.
You can also publish with restrictions.

Add `::[]` before the name of an attribute and specify "the identifier of a namespace [<sup id="f1">1</sup>](#1) you want allow accessing" in it.
In the example below, `x` is only exposed within the namespace of `f`.

```python
rec = {
    ::[f]x = 1
    .z = 0
}

f y = rec::x + y # OK
assert f(1) == 2
assert rec.z == 0 # OK
```

```python,compile_fail
rec = {
    ::[f]x = 1
}

f y = rec::x + y # OK
g y = rec::x + y # VisibilityError
```

> __Note__: Only the name of a function is currently supported as the namespace. The following are not implemented yet: the name of a record (`::[.record]`), the module (`::[module]`), and multiple namespaces separated by commas.

```python,checker_ignore
# foo.er
.record = {
    .a = {
        ::[.record]x = 0
        ::[module]y = 0
        .z = 0
    }
    _ = .a::x # OK
    _ = .a::y # OK
    _ = .a.z # OK
}

func x =
    _ = .record.a::x # VisibilityError
    _ = .record.a::y # OK
    _ = .record.a.z # OK
    None

_ = .record.a::x # VisibilityError
_ = .record.a::y # OK
_ = .record.a.z # OK
```

```python,checker_ignore
foo = import "foo"
_ = foo.record.a::x # VisibilityError
_ = foo.record.a::y # VisibilityError
_ = foo.record.a.z # OK
```

```python,checker_ignore
::[.record, func]x = 0
```

By the way, private attributes of a class are not accessible to subclasses.

```python,compile_fail
@Inheritable
C = Class {i = Int}

D = Inherit C
D.
    f self = self::i # VisibilityError
```

If you want to expose it to all subclasses, use `::[<: Self]`.
This is the equivalent of `protected` in other languages.

```python
@Inheritable
C = Class {::[<: Self]i = Int}

D = Inherit C
D.
    f self = self::i

d = D.new {i = 1}
assert d.f() == 1
```

If you want to be able to access from some subclass only, specify its name.

> __Note__: This is not implemented yet.

```python,checker_ignore
@Inheritable
C = Class {::[D]i = Int}

D = Inherit C
D.
    f self = self::i
```

<p align='center'>
    <a href='./20_ownership.md'>Previous</a> | <a href='./22_naming_rule.md'>Next</a>
</p>

---

<span id="1" style="font-size:x-small"><sup>1</sup> In Erg, a namespace refers to a set of correspondences between names and objects. Modules, functions, classes, records, and the identifiers of instant scopes are equated with namespaces. Since records, classes, and functions can be created without binding them to identifiers, they essentially create an anonymous namespace. However, when bound to an identifier, it is overwritten with the same name as the identifier. [↩](#f1) </span>
