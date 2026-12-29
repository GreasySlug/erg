# Module

Erg allows you to think of the file itself as a single record. This is called a module.

```python: foo.er
# foo.er
.i = 1
```

```python
# Defining the foo module is structurally the same as defining this record
foo = {.i = 1}
```

```python,checker_ignore
# bar.er
foo = import "foo"
print! foo # <module 'foo'>
assert foo.i == 1
```

Deconstruction assignment is possible like a record.

```python
{sin; cos} = import "math"
```

## Module Visibility

Directories as well as files can be modules.
However, by default Erg does not recognize directories as Erg modules. To have it recognized, create a file named `__init__.er`.
`__init__.er` is similar to `__init__.py` in Python.

```console
└─┬ bar
  └─ __init__.er
```

Now the `bar` directory is recognized as a module. If the only file in `bar` is `__init__.er`, there is not much point in having a directory structure, but it is useful if you want to bundle several modules into a single module. For example:

```console
└─┬ bar
  ├─ __init__.er
  ├─ baz.er
  └─┬ qux
    └─ __init__.er
```

```python,checker_ignore
# bar/__init__.er
.baz = import "./baz"
.qux = import "./qux"
```

From outside the `bar` directory, you can use like the following.

```python,checker_ignore
bar = import "bar"

bar.baz.p!()
bar.qux.p!()
```

`__init__.er` is not just a marker that makes a directory as a module, it also controls the visibility of the module.
Unlike Python, Erg modules are not importable by default.

```python,checker_ignore
# bar/__init__.er

# `./` points to the current directory. It can be omitted
.baz = import "./baz"

.f x: Int = .baz.f x
```

```python,checker_ignore
# bar/baz.er
qux = import "./qux"

.f x: Int = qux.f x
```

When you import a `bar` module from outside, the `baz` module will be accessible, but the `qux` module will not: it is only used by the other modules of the directory.

## circular dependencies

Erg allows you to define circular dependencies between modules.

```python,checker_ignore
# foo.er
bar = import "bar"

.f x = x
print! bar.g 1
```

```python,checker_ignore
# bar.er
foo = import "foo"

.g x = foo.f x
```

Functions can use what the other module defines. Elsewhere, only what it defines above the import can be used: the rest is not defined yet when the code is evaluated.
This includes functions that are called there.
The type of a variable that is defined by calling a function of its module has to be stated.

```python,checker_ignore
# foo.er
.x = 1
bar = import "bar"

.f n: Int = n + 1
.y: Int = .f(2)
print! bar.sum()
```

```python,checker_ignore
# bar.er
foo = import "foo"

.sum() = foo.x + foo.y # OK
.a = foo.x # OK
.b = foo.f 1 # NameError: cannot access f before the module that defines it is imported
```

In addition, An Erg module that is an entry point (i.e., a module that `__name__ == "__main__"`) cannot be the subject of circular references.

<p align='center'>
     <a href='./25_closure.md'>Previous</a> | <a href='./27_object_system.md'>Next</a>
</p>
