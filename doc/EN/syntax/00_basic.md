# Basics

> __Warning__: This document is incomplete. It has not been proofread (style, correct links, mistranslation, etc.). Also, Erg's syntax may be change destructively during version 0.*, and the documentation may not have been updated accordingly. Please be aware of this beforehand.
> If you find any errors in this document, please report then to [here form](https://forms.gle/HtLYRfYzWCAaeTGb6) or [GitHub repo](https://github.com/erg-lang/erg/issues/new?assignees=&labels=bug&template=bug_report.yaml). We would appreciate your suggestions.
>
> [Erg Book 日本語訳](https://erg-lang.org/the-erg-book/JA/)
>
> [Erg Book 繁體中文翻譯](https://erg-lang.org/the-erg-book/zh_TW/)
>
> [Erg Book 简体中文翻译](https://erg-lang.org/the-erg-book/zh_CN/)

This document describes the basic syntax of Erg.
If you already have experience with languages such as Python, please refer to the [quick tour](quick_tour.md) for an overview.
There is also [standard API docs](https://github.com/erg-lang/erg/tree/main/doc/JA/API), [type definition](https://github.com/erg-lang/erg/tree/main/crates/erg_compiler/lib/std.d) and [internal docs for contributors](https://erg-lang.org/dev-guide). If you need a detailed explanation of the syntax or Erg's internal architecture, please refer to those documents.

## Hello, World&excl;

First, let's do "Hello World".

```python
print!("Hello, World!")
```

This is almost identical to Python and other languages in the same family. The most striking feature is the `!`, the meaning of which will be explained [later](https://erg-lang.org/the-erg-book/07_side_effect.html#side-effects-and-procedures).
In Erg, parentheses `()` can be omitted unless there is some confusion in interpretation.
The omission of parentheses is similar to Ruby, but it is not possible to omit parentheses that can be interpreted in more than one way.

```python
f x = x
g x, y = x + y
x, y = 1, 2

print! "Hello, World!" # OK
print! "Hello,", "World!" # OK
print!() # OK
print! # OK, but this does not mean to call, simply to get `print!` as a callable object

print! f x # OK, interpreted as `print!(f(x))`
print!(g(x, y)) # OK
print! g(x, y) # OK
print! g(x, f y) # OK
print! g x, y # OK, interpreted as `print!(g(x, y))`
```

An inner call without parentheses takes all the arguments that follow it. If this is not what you want, use parentheses.

```python,compile_fail
f x = x
h x, y, z = x + y + z

print! h(1, f 2, 3) # NG, taken to mean `h(1, f(2, 3))`
```

## Scripts

Erg code is called a script. Scripts can be saved and executed in file format (.er).

## REPL/File Execution

To start REPL, simply type:

```sh
> erg
```

`>` mark is a prompt, just type `erg`.
Then the REPL should start.

```sh
> erg
Starting the REPL server...
Connecting to the REPL server...
Erg interpreter 0.2.4 (tags/?:, 2022/08/17  0:55:12.95) on x86_64/windows
>>>
```

Or you can compile from a file.

```sh
> 'print! "hello, world!"' >> hello.er

> erg hello.er
hello, world!
```

## Comments

The code after `#` is ignored as a comment. Use this to explain the intent of the code or to temporarily disable the code.

```python
# Comment
# `#` and after are ignored until a new line is inserted
#[
Multi-line comment
Everything from `#[` to `]#` is a comment.
]#
```

### Documentation Comments

`'''...'''` is a documentation comment. Note that unlike Python, it is defined outside of any class or function.

```python
'''
PI is a constant that is the ratio of the circumference of a circle to its diameter.
'''
PI = 3.141592653589793
'''
This function returns twice the given number.
'''
twice x = x * 2

'''
Documentation comments for the entire class
'''
C = Class {x = Int}
C.
    '''
    Method documentation comments
    '''
    double self = self::x * 2
```

> __Note__: Documentation comments are for tools such as the language server. They cannot be read from a program as `twice.__doc__` yet (it is `None`).

You can specify the language of the document by writing the language code immediately after the `'''`. The [Erg Language Server](https://github.com/erg-lang/erg/tree/main/crates/els) will then display documents in the Markdown format for each language version (The default language is English).
See [here](https://github.com/erg-lang/erg/blob/main/doc/EN/dev_guide/i18n_messages.md) for registered language codes.

```python
'''
Answer to the Ultimate Question of Life, the Universe, and Everything.
cf. https://www.google.co.jp/search?q=answer+to+life+the+universe+and+everything
'''
'''japanese
生命、宇宙、そして全てについての究極の謎への答え
参照: https://www.google.co.jp/search?q=answer+to+life+the+universe+and+everything
'''
ANSWER = 42
```

Also, if you specify `erg`, it will be displayed as Erg's sample code.

```python
'''
the identity function, does nothing but returns the argument
'''
'''erg
assert id(1) == 1
assert id("a") == "a"
'''
id x = x
```

## Expressions, separators

A script is a series of expressions. An expression is something that can be calculated or evaluated, and in Erg almost everything is an expression.
Each expression is separated by a separator - either a new line or a semicolon `;`-.
Erg scripts are basically evaluated from left to right, top to bottom.

```python
n = 1 # assignment expression
f x, y = x + y # function definition
f(1, 2) # function-call expression
1 + 1 # operator-call expression
f(1, 2); 1 + 1
```

As shown below, there is a syntax called instant block that takes the last expression evaluated in the block as the value of the variable.
This differs from a function with no arguments, which does not add `()`. Note that instant blocks are evaluated only once on the fly.

```python
i =
    x = 1
    x + 1
assert i == 2
```

This cannot be accomplished with a semicolon (`;`).

```python,compile_fail
i = (x = 1; x + 1) # SyntaxError: cannot use `;` in parentheses
```

## Indentation

Erg, like Python, uses indentation to represent blocks. There are three operators (special forms) that trigger the start of a block: `=`, `->`, and `=>` (In addition, `:` and `|`, although not operators, also produce indentation). The meanings of each are described later.

```python
f x, y =
    x + y

for! 0..9, i =>
    print! i

for! 0..9, i =>
    print! i; print! i

x: Int = 5
ans = match x:
    0 -> "zero"
    (_: 1..9) -> "1 digit"
    (_: 10..99) -> "2 digits"
    _ -> "unknown"
assert ans == "1 digit"
```

If a line is too long, it can be broken using `\`.

```python
x, y, z = 1, 2, 3

# this does not mean `x + y + z`, but means `x; +y; +z`
x
+ y
+ z

# this means `x + y + z`
sum_ = x \
+ y \
+ z
assert sum_ == 6
```

<p align='center'>
    Previous | <a href='./01_literal.md'>Next</a>
</p>
