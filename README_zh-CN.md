# The Erg Programming Language

<div align="center">
    <img width="500" src="./assets/erg_logo_with_slogan.svg">
</div>

<br>这是[Erg](https://erg-lang.org/)的主要源代码库。它包含编译器和文档

<p align='center'>
    <a href="https://github.com/erg-lang/erg/releases"><img alt="Build status" src="https://img.shields.io/github/v/release/erg-lang/erg.svg"></a>
    <a href="https://github.com/erg-lang/erg/actions/workflows/main.yml"><img alt="Build status" src="https://github.com/erg-lang/erg/actions/workflows/main.yml/badge.svg"></a>
    <a href="https://discord.gg/zfAAUbgGr4" rel="nofollow"><img alt="Discord" src="https://img.shields.io/badge/Discord-%235865F2.svg?logo=discord&amp;logoColor=white" style="max-width: 100%;"></a>
<br>
    <a href="https://erg-lang.org/web-ide/" data-size="large">
        <img src="https://img.shields.io/static/v1?style=for-the-badge&label=&message=playground&color=green">
    </a>
</p>

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3DREADME.md%26commit_hash%3D41bf14629b6c5ae206376ae01a6d67926ea22a99)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=README.md&commit_hash=41bf14629b6c5ae206376ae01a6d67926ea22a99)

## Erg可以推荐给以下人员&colon;

* 希望有类似Rust的健壮性和舒适的编译器支持，然而，又不需要像Rust那样的冗长的类型规范和内存管理模型
* 对Python不满意，但无法下定决心放弃Python代码资产
* 希望有一个像ML那样简单而一致的语言
* 希望有一个实用的通用语言，有依赖/反射类型
* 想要一种像Scala一样的语言，既面向对象，又使用函数式编程

## 特征

> 某些功能尚未实现。有关实施情况请查看 [TODO.md](./TODO.md) 了解实施情况

1. 稳健性

    Erg有一个智能而强大的类型系统。例如: Erg 可以在编译时检查: 空值（Option类型）、除以零的情况、数组中的超出范围的地址

    ```python
    rand = pyimport "random"

    l = [1, 2, 3]
    assert l in [Nat; 3] # 类型检查
    assert l in [1..3; 3] # 更详细
    l2 = l.push(rand.choice! 0..10)
    assert l2 in [0..10; 4]
    assert l2 + [3, 5, 7] in [0..10; 7]
    # 这将导致下标错误，Erg可以在编译时发现它
    l2[10] # 下标错误: `l2`只有7个元素，但却被访问了第11个元素

    2.times! do!:
        print! "hello, ", end := ""
    # => hello, hello,
    -2.times! do!:
        print! "hello, ", end := ""
    # 类型错误: `.times!`是`Nat`(0或更大整数)的方法，不是`Int`的

    {Meter; Sec; meter; kg; sec} = import "unit"

    velocity x: Meter, t: Sec = x / t

    v = velocity 3kg, 2sec # 类型错误: `x`的类型不匹配: 预期为`Meter`，找到`Kg`
    v = velocity 3meter, 2sec # v == 1.5 m/s
    ```

2. 简洁性

    Erg由一个非常简单的语法组成，与其他语言相比，它可以大大减少代码量。然而，其功能并不逊色于它们

    由于类型推理系统很强大，你可以像动态类型语言一样编码

    ```python
    fib 0 = 0
    fib 1 = 1
    fib n = fib(n - 1) + fib(n - 2)
    assert fib(10) == 55
    ```

    甚至for和while表达式也只是子程序之一，所以这是可能的

    ```python
    loop! block! = while! do! True, block!

    # equals to `while! do(True), do! print! "hello"`
    loop! do!:
        print! "hello"
    ```

3. 函数式 & 面向对象

    Erg是一种纯面向对象的语言，一切都是对象。类型，函数和运算符都是对象。另一方面，Erg也是一种函数式语言
    Erg要求在引起副作用或改变内部状态的代码上放置某些种类的标记，这可以使代码的复杂性局部化，这将大大改善代码的可维护性

    ```python
    # 函数式风格（不可变），与Python中的`sorted(list)`相同
    immut_arr = [1, 3, 2]
    assert immut_arr.sort() == [1, 2, 3]
    # Object-oriented style (mutable)
    mut_arr = ![1, 3, 2]
    mut_arr.sort!()
    assert mut_arr == [1, 2, 3]
    i = !1
    i.update! old -> old + 1
    assert i == 2

    # 函数不能引起副作用
    inc i: Int! =
        i.update! old -> old + 1
    # 语法错误: 不能在函数中调用程序性方法
    # 提示: 只有可变类型的方法才能改变对象的状态

    # 使用大量副作用的代码是多余的，所以你自然会写纯代码
    Counter! = Inherit Int!
    Counter!.
        new i: Int = Counter! !i
        inc! ref! self =
            self.update! old -> old + 1

    c = Counter!.new 1
    c.inc!()
    assert c == 2
    ```

4. 互操作性

    Erg内部与Python兼容，可以零成本导入Python API

    ```python
    # 使用内置的Python模块
    math, time = pyimport "math", "time"
    {sin; pi} = math
    # 使用外部Python模块
    tqdm = pyimport "tqdm"

    print! sin pi # 1.2246467991473532e-16
    for! tqdm.tqdm(0..99), i =>
        time.sleep! 0.01 * i
    ```

5. 可读的错误信息

    Erg强调了错误信息的可读性；Erg是一种对程序员友好的语言, ~~不像C++.~~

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

## 要求

[Python3 (3.11~3.15)](https://www.python.org/) 解释器是必需的。如果计算机上已安装它，则无需进行任何设置

## 安装

Erg 会编译成 Python 字节码，因此无论用哪种方式安装，机器上都需要 Python 3.11 以上的解释器。

### 安装脚本（推荐）

Linux 和 macOS：

```sh
curl -fsSL https://raw.githubusercontent.com/erg-lang/erg/main/install.sh | sh
```

Windows (PowerShell)：

```powershell
irm https://raw.githubusercontent.com/erg-lang/erg/main/install.ps1 | iex
```

它会把最新的[发布版本](https://github.com/erg-lang/erg/releases)安装到`~/.erg`，并打印需要加入`PATH`的那一行。不需要 Rust 工具链。可用`ERG_INSTALL_DIR`指定安装位置，用`ERG_VERSION`（例如`0.6.53`）指定版本。

### 通过cargo-binstall安装

```sh
cargo binstall erg
```

它不编译，而是直接获取同一个发布二进制文件，并放到 cargo 安装可执行文件的位置。可执行文件自身带有标准库，因此无需再放置任何东西。

### 手动安装预编译的二进制文件

每个[发布版本](https://github.com/erg-lang/erg/releases)都附带 Linux (x86_64, aarch64, armv7)、macOS (x86_64, aarch64) 和 Windows (x86_64, i686) 的二进制文件。

```sh
curl -LO https://github.com/erg-lang/erg/releases/latest/download/erg-x86_64-unknown-linux-gnu.tar.gz
tar xzf erg-x86_64-unknown-linux-gnu.tar.gz
./erg --version
```

压缩包中`erg`可执行文件与标准库(`lib`)并列存放。`erg`按以下顺序查找标准库：`ERG_PATH`、可执行文件旁边或其上一级（`<prefix>/bin/erg`配`<prefix>/lib`的形式同样可用），最后是可执行文件自身携带的副本（会展开到`~/.erg/dist`）。所以只有可执行文件也能运行；只有在想修改标准库时才需要把`lib`一起移动。（在本节写成之前的版本只读取`ERG_PATH`，那种情况下必须设置。）

### 通过Cargo安装（Rust 包管理器）

```sh
cargo install erg
```

### 从源代码构建

从源代码构建需要 Rust 工具链

```sh
git clone https://github.com/erg-lang/erg.git
cd erg
cargo build --release
```

### 使用Nix构建

如果你已经安装了 [Nix](https://nixos.org/), 则以下命令将在项目文件夹 `result/bin/erg` 下生成二进制文件

```sh
git clone https://github.com/erg-lang/erg.git
cd erg
nix-build
```

如果您已启用 [Nix Flakes](https://wiki.nixos.org/wiki/Flakes)

```sh
git clone https://github.com/erg-lang/erg.git
cd erg
nix build
```

### Flags

通过启用`--features`标志，你可以自定义构建和安装

* 你可以通过`--features {language}`来设置错误信息语言

```sh
--features japanese
--features simplified_chinese
--features traditional_chinese
```

还有更多的语言将被加入（我们正在寻找翻译者。请加入[翻译项目](./doc/zh_CN/dev_guide/i18n_messages.md)）

* 安装和构建ELS（Erg语言服务器）
  * `--features els`
* 设置成调试模式（针对贡献者）
  * `--features debug`
* 完整的REPL体验
  * `--features full-repl`
* 使显示效果更好
  * `--features unicode` and `--features pretty`
* 启用所有功能(除了为语言开发者提供)
  * `features full`
* 参见[这里](https://github.com/erg-lang/erg/blob/main/doc/zh_CN/dev_guide/build_features.md)了解更多标志。

## 使用方法

运行文件时，它会先被编译为Python字节码，然后执行：

```sh
erg examples/helloworld.er   # 编译并运行
erg -c "print! 1 + 1"        # 运行单行代码
erg                          # 启动REPL
```

输出是普通的`.pyc`文件，因此`python examples/helloworld.pyc`可以在没有Erg的机器上运行同一个程序。

编译器的每个阶段也都是子命令：

| 命令 | 作用 |
| ---- | ---- |
| `erg run <file>` | 编译并运行。这是默认模式，名称可以省略 |
| `erg check <file>` | 做类型、副作用和所有权检查，不生成`.pyc` |
| `erg compile <file>` | 生成`<file>.pyc`后结束 |
| `erg transpile <file>` | 生成Python脚本而非字节码（尚未覆盖全部特性） |
| `erg lint <file>` | 报告未使用的变量等问题 |
| `erg fmt <file>` | 就地格式化；`--stdout`和`--check`不会改写文件 |
| `erg read <file>.pyc` | 反汇编字节码 |
| `erg server` | 启动语言服务器（需要`--features els`） |
| `erg pack` | 运行包管理器（需要安装[poise](https://github.com/erg-lang/poise)） |
| `erg lex` / `parse` / `desugar` / `typecheck` | 输出某一中间结果，用于调试编译器 |

`erg`默认面向构建时检测到的解释器。若要面向另一个解释器，请用`--py-command`指定，
生成的字节码就会面向该解释器的版本：

```sh
erg --py-command python3.12 examples/helloworld.er
```

选项要写在文件路径之前，路径之后的内容会作为参数传给程序。
全部选项见[doc/EN/command_options.md](./doc/EN/command_options.md)。

## 编辑器支持

Erg语言服务器ELS就在本仓库中，启用`els`特性后会内置到`erg`里，所有发布的二进制文件都已启用：

```sh
cargo install erg --features els   # 仅自行构建时需要
erg server                         # 编辑器启动的命令，通过标准输入输出使用LSP
```

它支持补全、诊断、悬停、跳转到定义、查找引用、重命名、内嵌提示、代码操作、调用层次和格式化。
完整列表见[crates/els/README.md](./crates/els/README.md)。

在VS Code中，[vscode-erg](https://github.com/erg-lang/vscode-erg)提供语法高亮并自动启动服务器。
其他LSP客户端也可以通过运行`erg server`来使用。

## 文档

| 位置 | 内容 |
| ---- | ---- |
| [Erg Book](https://erg-lang.org/the-erg-book/zh_CN/) | 从基础开始介绍这门语言（[源文件](./doc/zh_CN/syntax/00_basic.md)） |
| [API参考](./doc/zh_CN/API/index.md) | 内置类型与标准库 |
| [从Python迁移](./doc/zh_CN/migration_from_py.md) | 哪些变了，哪些没变 |
| [命令行选项](./doc/EN/command_options.md) | 全部子命令与标志 |
| [工具](./doc/zh_CN/tools/index.md) | REPL、格式化工具、包管理器、测试 |
| [FAQ](./doc/zh_CN/faq_general.md) | 综合、[语法](./doc/zh_CN/faq_syntax.md)与[技术](./doc/zh_CN/faq_technical.md)问题 |
| [开发者指南](./doc/zh_CN/dev_guide/README.md) | 编译器内部结构与开发方式 |
| [在线试用](https://erg-lang.org/web-ide/) | 无需安装，在浏览器中运行Erg |

[examples/](./examples)中每个特性都有一个简短的示例程序，实现进度见[TODO.md](./TODO.md)。

## 贡献

贡献永远受到欢迎

想要开始贡献，请查看 [CONTRIBUTING.md](https://github.com/erg-lang/erg/blob/main/CONTRIBUTING.md)

如果您有任何疑问，请随时在 [Discord channel](https://discord.gg/zfAAUbgGr4) 上提问

## License

在此存储库[assets](./assets)和[doc](./doc)文件夹内的所有文件使用[CC-BY-4.0](./doc/LICENSE)授权。其余文件使用[Apache License 2.0](./LICENSE-APACHE) + [MIT License](./LICENSE-MIT)授权

关于第三方crates的制作人员，请参阅: [THIRD_PARTY_CREDITS.md](./THIRD_PARTY_CREDITS.md)（英文）
