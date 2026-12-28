# The Erg Programming Language

<div align="center">
    <img width="500" src="./assets/erg_logo_with_slogan.svg">
</div>

<br>This is the main source code repository for [Erg](https://erg-lang.org/). This contains the compiler and documentation.

<p align='center'>
    <a href="https://github.com/erg-lang/erg/releases"><img alt="Build status" src="https://img.shields.io/github/v/release/erg-lang/erg.svg"></a>
    <a href="https://github.com/erg-lang/erg/actions/workflows/main.yml"><img alt="Build status" src="https://github.com/erg-lang/erg/actions/workflows/main.yml/badge.svg"></a>
    <a href="https://discord.gg/zfAAUbgGr4" rel="nofollow"><img alt="Discord" src="https://img.shields.io/badge/Discord-%235865F2.svg?logo=discord&amp;logoColor=white" style="max-width: 100%;"></a>
<br>
    <a href="https://erg-lang.org/web-ide/" data-size="large">
        <img src="https://img.shields.io/static/v1?style=for-the-badge&label=&message=playground&color=green">
    </a>
<br>
    <a href='./README_JA.md'>日本語</a> | <a href='./README_zh-CN.md'>简体中文</a> | <a href='./README_zh-TW.md'>繁體中文</a>
</p>

## Erg can be recommended to a person that&colon;

* wants Rust-like robustness and comfortable compiler support, and yet, doesn't need the verbose type specifications & memory management model like Rust.
* frustrated with Python, but can't throw away Python code assets.
* wants a simple and consistent language like ML.
* wants a practical general-purpose language with dependent/refinement types.
* wants a language like Scala that can be used both object-oriented and functional.

## Features

> Some features are not yet implemented. Please see [TODO.md](./TODO.md) for implementation status.

1. Robustness

    Erg has a smart & powerful type system. For example, Erg can do null checking (Option type), division by zero, and out-of-range addresses in arrays at compile time.

    ```python
    rand = pyimport "random"

    l = [1, 2, 3]
    assert l in [Nat; 3] # type checking
    assert l in [1..3; 3] # more detailed
    l2 = l.push(rand.choice! 0..10)
    assert l2 in [0..10; 4]
    assert l2 + [3, 5, 7] in [0..10; 7]
    # This causes an IndexError, Erg can detect it at compile time
    l2[10] # IndexError: `l2` has 7 elements but was accessed the 11th element

    2.times! do!:
        print! "hello, ", end := ""
    # => hello, hello,
    -2.times! do!:
        print! "hello, ", end := ""
    # TypeError: `.times!` is a method of `Nat` (0 or more Int), not `Int`

    {Meter; Sec; meter; kg; sec} = import "unit"

    velocity x: Meter, t: Sec = x / t

    v = velocity 3kg, 2sec # TypeError: the type of `x` was mismatched: expect `Meter`, found `Kg`
    v = velocity 3meter, 2sec # v == 1.5 m/s
    ```

2. Simplicity

    Erg consists of a very simple syntax, which can significantly reduce the amount of code compared to other languages. However, its functionality is not inferior to them.

    Since the type inference system is powerful, you can code like a dynamically typed language.

    ```python
    fib 0 = 0
    fib 1 = 1
    fib n = fib(n - 1) + fib(n - 2)
    assert fib(10) == 55
    ```

    Even for and while expressions are just one of the subroutines, so this is possible.

    ```python
    loop! block! = while! do! True, block!

    # equals to `while! do(True), do! print! "hello"`
    loop! do!:
        print! "hello"
    ```

3. Functional & Object-oriented

    Erg is a pure object-oriented language. Everything is an object; types, functions, and operators are all objects. On the other hand, Erg is also a functional language.
    Erg requires some kinds of markers to be placed on code that causes side effects or changes internal state, which can localize the complexity of code. This will greatly improve the maintainability of your code.

    ```python
    # Functional style (immutable), same as `sorted(list)` in Python
    immut_arr = [1, 3, 2]
    assert immut_arr.sort() == [1, 2, 3]
    # Object-oriented style (mutable)
    mut_arr = ![1, 3, 2]
    mut_arr.sort!()
    assert mut_arr == [1, 2, 3]
    i = !1
    i.update! old -> old + 1
    assert i == 2

    # Functions cannot cause side effects
    inc i: Int! =
        i.update! old -> old + 1
    # SyntaxError: cannot call a procedural method in a function
    # hint: only methods of mutable types can change the state of objects

    # Code that uses a lot of side effects is redundant, so you will naturally write pure code
    Counter! = Inherit Int!
    Counter!.
        new i: Int = Counter! !i
        inc! ref! self =
            self.update! old -> old + 1

    c = Counter!.new 1
    c.inc!()
    assert c == 2
    ```

4. Interoperability

    Erg is internally compatible with Python and can import the Python API at zero cost.

    ```python
    # using built-in Python modules
    math, time = pyimport "math", "time"
    {sin; pi} = math
    # using an external Python module
    tqdm = pyimport "tqdm"

    print! sin pi # 1.2246467991473532e-16
    for! tqdm.tqdm(0..99), i =>
        time.sleep! 0.01 * i
    ```

5. Readable Error Messages

    Erg emphasizes the readability of error messages; Erg is a programmer-friendly language, ~~unlike C++.~~

    ```python
    proc! x =
        l = [1, 2, 3]
        l.push!(x)
        l
    ```

    ```console
    Error[#12]: File example.er, line 3, in <module>::proc!
    2│     l = [1, 2, 3]
    3│     l.push!(x)
             ^^^^^
    AttributeError: List object has no attribute `.push!`
    hint: to update the internal state of an object, make it mutable by using `!` operator
    hint: `List` has `push`, see https://erg-lang.github.io/docs/prelude/List/##push for more information
    hint: `List!` has `push!`, see https://erg-lang.github.io/docs/prelude/List!/##push! for more information
    ```

## Requirements

A [Python3 (3.11~3.15)](https://www.python.org/) interpreter is required. If it is already installed on your machine, no setup is required.

## Installation

Erg compiles to Python bytecode, so a Python 3.11+ interpreter has to be on the machine however you install Erg.

### Installer (recommended)

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/erg-lang/erg/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/erg-lang/erg/main/install.ps1 | iex
```

This downloads the latest [release](https://github.com/erg-lang/erg/releases) into `~/.erg` and prints the line to add to your `PATH`. No Rust toolchain is needed. Set `ERG_INSTALL_DIR` to install elsewhere and `ERG_VERSION` (e.g. `0.6.53`) to pick a version.

### Installing by cargo-binstall

```sh
cargo binstall erg
```

This fetches the same release binary instead of building it, and puts it wherever cargo installs binaries. The executable carries the standard library inside it, so nothing else has to be placed anywhere.

### Installing a prebuilt binary by hand

Every [release](https://github.com/erg-lang/erg/releases) carries a binary for Linux (x86_64, aarch64, armv7), macOS (x86_64, aarch64) and Windows (x86_64, i686).

```sh
curl -LO https://github.com/erg-lang/erg/releases/latest/download/erg-x86_64-unknown-linux-gnu.tar.gz
tar xzf erg-x86_64-unknown-linux-gnu.tar.gz
./erg --version
```

The archive holds the `erg` executable and the standard library (`lib`) side by side. `erg` looks for the library in three places, in this order: `ERG_PATH`, beside the executable or one level up (so `<prefix>/bin/erg` with `<prefix>/lib` works too), and finally the copy built into the executable itself, which it unpacks under `~/.erg/dist`. So the executable alone is enough; move `lib` along with it only if you want to edit the library. (A release published before this section was written looks only at `ERG_PATH`, so set it there.)

### Installing by cargo (Rust package manager)

```sh
cargo install erg
```

### Building from source

Building from source code requires the Rust toolchain.

```sh
git clone https://github.com/erg-lang/erg.git
cd erg
cargo build --release
```

### Building by Nix

If you've been installed [Nix](https://nixos.org/), the following command will be generate binary into `result/bin/erg` under the project.

```sh
git clone https://github.com/erg-lang/erg.git
cd erg
nix-build
```

If you've been enabled [Nix Flakes](https://wiki.nixos.org/wiki/Flakes).

```sh
git clone https://github.com/erg-lang/erg.git
cd erg
nix build
```

### Flags

By enabling the `--features` flag, you can customize the installation and build.

* You can change the language of the error message by using  `--features {language}`

```sh
--features japanese
--features simplified_chinese
--features traditional_chinese
```

And more languages will be added (we are looking for translators. Please join the [Translation Project](./doc/EN/dev_guide/i18n_messages.md)).

Other flags:

* Install and build ELS (Erg Language Server)
  * `--features els`
* Debugging mode (for contributors)
  * `--features debug`
* Rich REPL experience (cursor movement, pasting, history, etc.)
  * `--features full-repl`
* Makes the display look better
  * `--features unicode` and `--features pretty`
* Enable all features (exclude features for developers)
  * `--features full`
* See [here](https://github.com/erg-lang/erg/blob/main/doc/EN/dev_guide/build_features.md) for more flags.

## Usage

Running a file compiles it to Python bytecode and executes it:

```sh
erg examples/helloworld.er   # compile and run
erg -c "print! 1 + 1"        # run a one-liner
erg                          # start the REPL
```

The result is an ordinary `.pyc`, so `python examples/helloworld.pyc` runs the same
program on a machine that has no Erg.

Each stage of the compiler is also a subcommand:

| Command | What it does |
| ------- | ------------ |
| `erg run <file>` | Compile and run. This is the default, so the name can be left out |
| `erg check <file>` | Type, side-effect and ownership checks; no `.pyc` is written |
| `erg compile <file>` | Write `<file>.pyc` and stop |
| `erg transpile <file>` | Write a Python script instead of bytecode (not every feature is covered yet) |
| `erg lint <file>` | Report unused variables and similar problems |
| `erg fmt <file>` | Reformat in place; `--stdout` and `--check` leave the file alone |
| `erg read <file>.pyc` | Disassemble bytecode |
| `erg server` | Start the language server (needs `--features els`) |
| `erg pack` | Run the package manager ([poise](https://github.com/erg-lang/poise) has to be installed) |
| `erg lex` / `parse` / `desugar` / `typecheck` | Dump one intermediate result, for debugging the compiler |

`erg` targets the interpreter it was built against. To target another one, name it with
`--py-command`, and the bytecode is written for that interpreter's version:

```sh
erg --py-command python3.12 examples/helloworld.er
```

Options go before the file path; anything after it is passed to the program.
[doc/EN/command_options.md](./doc/EN/command_options.md) lists every one of them.

## Editor support

ELS, the Erg language server, lives in this repository and is built into `erg` when the
`els` feature is on, which is the case for every released binary:

```sh
cargo install erg --features els   # only needed if you build it yourself
erg server                         # what an editor launches; speaks LSP over stdin/stdout
```

It answers completion, diagnostics, hover, go-to-definition, find references, rename,
inlay hints, code actions, call hierarchy and formatting.
[crates/els/README.md](./crates/els/README.md) has the full list.

For VS Code, [vscode-erg](https://github.com/erg-lang/vscode-erg) adds syntax
highlighting and starts the server for you. Any other LSP client works too, by running
`erg server`.

## Documentation

| Where | What |
| ----- | ---- |
| [The Erg Book](https://erg-lang.org/the-erg-book/) | The language, from the basics ([source](./doc/EN/syntax/00_basic.md)) |
| [API reference](./doc/EN/API/index.md) | Built-in and standard library types |
| [Migrating from Python](./doc/EN/migration_from_py.md) | What changes, and what does not |
| [Command line options](./doc/EN/command_options.md) | Every subcommand and flag |
| [Tools](./doc/EN/tools/index.md) | REPL, formatter, package manager, tests |
| [FAQ](./doc/EN/faq_general.md) | General, [syntax](./doc/EN/faq_syntax.md) and [technical](./doc/EN/faq_technical.md) questions |
| [Developer guide](./doc/EN/dev_guide/README.md) | The compiler's internals and how to work on them |
| [Playground](https://erg-lang.org/web-ide/) | Run Erg in a browser, nothing to install |

[examples/](./examples) holds a short program per feature, and
[TODO.md](./TODO.md) tracks what is implemented.

## Contribution

Contributions are always welcome!
To get started with contributions, please look [CONTRIBUTING.md](https://github.com/erg-lang/erg/blob/main/CONTRIBUTING.md).

If you have any questions, please feel free to ask them on the [Discord channel](https://discord.gg/zfAAUbgGr4).

## License

All files in the [assets](./assets) and [doc](./doc) folders are licensed with [CC-BY-4.0](./doc/LICENSE). The rest of the files in this repository are licensed with [Apache License 2.0](./LICENSE-APACHE) + [MIT License](./LICENSE-MIT).

For credits about third party crates, see [THIRD_PARTY_CREDITS.md](./THIRD_PARTY_CREDITS.md).
