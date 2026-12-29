# error handling system

Mainly use Result type.
In Erg, the compiler gives a warning if you throw away an Error type object.

## Exceptions, interop with Python

Erg does not have an exception mechanism (Exception). When importing a Python function

* Set return value to `T or Error` type
* `T or Panic` type (may cause runtime error)

There are two options, `pyimport` defaults to the latter. If you want to import as the former, use
Specify `Error` in `pyimport` `exception_type` (`exception_type: {Error, Panic}`).

> __Note__: `exception_type` is not implemented yet. An exception can be caught with the procedure `try!` of the `exception` module.

```python
exc = import "exception"

i = exc.try! do! int("a"), _ => 0
assert i == 0
```

## Exceptions and Result types

The `Result` type represents values ​​that may be errors. Error handling with `Result` is superior to the exception mechanism in several ways.
First of all, it's obvious from the type definition that the subroutine might throw an error, and it's also obvious when you actually use it.

```python,checker_ignore
# Python
try:
    x = foo().bar()
    y = baz()
    qux()
except e:
    print(e)
```

In the above example, it is not possible to tell from this code alone which function raised the exception. Even going back to the function definition, it's hard to tell if the function throws an exception.

```python
foo!(): Str or Error = "foo"
baz!(): Int = 1
qux!(): Int or Error = Error "qux! failed"

# Erg
run!(): Int or Error =
    x = foo!()?.upper()
    y = baz!()
    print! x, y
    qux!()?

result = run!()
if! result in Error, do!:
    print! result.msg # qux! failed
```

On the other hand, in this example we can see that `foo!` and `qux!` can raise an error.
Precisely `y` could also be of type `Result`, but you'll have to deal with it eventually to use the value inside.

The benefits of using the `Result` type don't stop there. The `Result` type is also thread-safe. This means that error information can be (easily) passed between parallel executions.

## Context

Since the `Error`/`Result` type alone does not cause side effects, unlike exceptions, it cannot have information such as the sending location (Context), but if you use the `.context` method, you can put information in the `Error` object. can be added. The `.context` method is a type of method that consumes the `Error` object itself and creates a new `Error` object. They are chainable and can hold multiple contexts.

```python
f(): Int or Error =
    Error("not implemented yet").context("to be implemented in ver 1.2").context("and more hints ...")

e = f()
assert e in Error
assert e.msg == "not implemented yet"
# If the error is not handled, the hints are displayed with it:
# hint: to be implemented in ver 1.2
# hint: and more hints ...
# Error: not implemented yet
```

Note that `Error` attributes such as `.msg` and `.kind` are not secondary, so they are not context and cannot be overridden as they were originally created.

## Stack trace

The `Result` type is often used in other languages ​​because of its convenience, but it has the disadvantage of making it difficult to understand the source of an error compared to the exception mechanism.
Therefore, in Erg, the `Error` object has an attribute called `.stack`, and reproduces a pseudo-exception mechanism-like stack trace.
`.stack` is a list of the subroutines the error went through. Each time an Error object is returned by `?`, the subroutine is pushed onto the `.stack`.
And if it is `?`ed or `.unwrap`ed in a context where `return` is not possible, it will panic with a traceback.

```python
try_some(x: Int): Int or Error =
    if x > 0, do x, do Error "must be positive"

f(x: Int): Int or Error =
    y = try_some(x)?
    y + 1

g(x: Int): Int or Error =
    y = f(x)?
    y * 2

i = g(1)?
assert i == 4

e = g(-1)
assert e in Error
assert e.stack[0].name == "f"
assert e.stack[1].name == "g"

# `g(-1)?` stops the program here:
# Traceback (most recent call first):
#   f, line 5, file "foo.er"
#   5 | y = try_some(x)?
#   g, line 9, file "foo.er"
#   9 | y = f(x)?
#   <module>, line 20, file "foo.er"
#   20 | g(-1)?
# Error: must be positive
```

## Panic

Erg also has a mechanism for dealing with unrecoverable errors called __panicing__.
An unrecoverable error is an error caused by an external factor such as a software/hardware malfunction, an error so fatal that it makes no sense to continue executing the code, or an error unexpected by the programmer. Etc. If this happens, the program will be terminated immediately, because the programmer's efforts cannot restore normal operation. This is called "panicing".

Panic is done with the `panic` function.

```python
div(x: Int, y: Int): Int =
    if y == 0:
        do panic "division by zero"
        do x // y

assert div(6, 3) == 2
# div(6, 0) stops the program
```

<p align='center'>
    <a href='./31_decorator.md'>Previous</a> | <a href='./33_pipeline.md'>Next</a>
</p>
