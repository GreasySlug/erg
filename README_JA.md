# The Erg Programming Language

<div align="center">
    <img width="500" src="./assets/erg_logo_with_slogan.svg">
</div>

<br>こちらは[Erg](https://erg-lang.org/)のメインリポジトリです。コンパイラとドキュメントが置かれています。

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

## Ergはこんな人におすすめです&#58;

* Rustのような静的型付き言語で堅牢かつ快適にコーディングしたい
* しかし、煩雑な型定義やメモリ管理は避けたい
* Pythonに不満があるが、Pythonのコード資産を捨てきる決心が付かない
* MLのようにシンプルで一貫性のある言語を使いたい
* 依存型/篩型を持つ実用的な汎用言語を使いたい
* Scalaのように関数型とオブジェクト指向が高度に融合された言語を使いたい

## 特徴

> いくつかの機能は未実装です。実装状況は[TODO.md](./TODO.md)を御覧ください。

1. 堅牢性

    Ergは賢くパワフルな型システムを持っています。コンパイル時のnullチェック(Option型)はもちろん可能で、ゼロ除算や配列の範囲外アクセスまでもがコンパイル時に検出できます。

    ```python
    rand = pyimport "random"

    l = [1, 2, 3]
    assert l in [Int; 3] # 型チェック
    assert l in [1..3; 3] # さらに詳細に
    l2 = l.push(rand.choice! 0..10)
    assert l2 in [0..10; 4]
    assert l2 + [3, 5, 7] in [0..10; 7]
    # これはIndexErrorを引き起こしますが、コンパイル時に検出できます
    l2[10] # IndexError: `l2`は7つの要素を持っていますが、11番目の要素のアクセスしようとしています

    2.times! do!:
        print! "hello, ", end := ""
    # => hello, hello,
    -2.times! do!:
        print! "hello,", end := ""
    # TypeError: `.times!`は`Nat`(0以上のInt)のメソッドです、`Int`ではありません

    {Meter; Sec; Kg; meter; sec} = import "unit"

    velocity x: Meter, t: Sec = x / t

    v = velocity 3kg, 2sec # TypeError: `x`の型が適合しません。`Meter`を予期しましたが、`Kg`が渡されました
    v = velocity 3meter, 2sec # v == 1.5 m/s
    ```

2. 簡潔性

    Ergはとてもシンプルな文法からなり、コードもシンプルに書き上げられます。しかし、その機能の豊富さは他の言語に劣りません。
    型推論機構は非常に強力であり、まるで動的型付け言語かのように書くことができます。

    ```python
    fib 0 = 0
    fib 1 = 1
    fib n = fib(n - 1) + fib(n - 2)
    assert fib(10) == 55
    ```

    for式やwhile式もサブルーチンの一つに過ぎません。以下のような芸当も可能です。

    ```python
    loop! block! = while! do! True, block!

    # `while! do(True), do! print! "hello"`と同じです
    loop! do!:
        print! "hello"
    ```

3. 関数型&オブジェクト指向

    Ergは純粋なオブジェクト指向言語です。全てはオブジェクトであり、型、関数、演算子も例外ではありません。
    一方、Ergは関数型言語でもあります。Ergでは副作用を引き起こすコードや内部状態を変更するコードに、ある種の記号を書く必要があり、これによりコードの複雑さを局所化することができます。これにより、コードのメンテナンス性が大幅に向上します。

    ```python
    # immutableな関数型スタイル、Pythonの`.sorted()`と同じです
    immut_arr = [1, 3, 2]
    assert immut_arr.sort() == [1, 2, 3]
    # mutableなオブジェクト指向スタイル
    mut_arr = ![1, 3, 2]
    mut_arr.sort!()
    assert mut_arr == [1, 2, 3]
    i = !1
    i.update! old -> old + 1
    assert i == 2

    # 関数は副作用を起こせません
    inc i: Int! =
        i.update! old -> old + 1
    # SyntaxError: 関数の中でプロシージャルメソッドは呼び出せません
    # ヒント: 可変型メソッドだけがオブジェクトの状態を変更できます

    # 副作用を多用するコードは自然と冗長になるため、自然と純粋なコードを書くように動機づけられます
    Counter! = Inherit Int!
    Counter!.
        new i: Int = Counter! !i
        inc! ref! self =
            self.update! old -> old + 1

    c = Counter!.new 1
    c.inc!()
    assert c == 2
    ```

4. 相互運用性

    Ergは内部的にPythonと互換性があり、PythonのAPIをゼロコストで呼び出すことが出来ます。

    ```python
    # Pythonのビルトインモジュールを使います
    math, time = pyimport "math", "time"
    {sin; pi} = math
    # Pythonの外部モジュールを使います
    tqdm = pyimport("tqdm")

    print! sin pi # 1.2246467991473532e-16
    for! tqdm.tqdm(0..99), i =>
        time.sleep! 0.01 * i
    ```

5. 読みやすいエラーメッセージ

    Ergはエラーメッセージの読みやすさを重視しています。~~C++とは異なり~~Ergはプログラマに寄り添う言語です。

    ```python
    proc! x =
        l = [1, 2, 3]
        l.push!(x)
        l
    ```

    ```console
    Error[#12]: ファイル example.er, 3行目, <module>::proc!
    2│     l = [1, 2, 3]
    3│     l.push!(x)
             ^^^^^
    AttributeError: Listオブジェクトは`.push!`という属性を持っていません
    ヒント: オブジェクトの内部状態を変更したい場合は、`!`演算子を使って可変化してください
    ヒント: `List`は`push`メソッドを持っています、詳しくは https://erg-lang.github.io/docs/prelude/List/##push を参照してください
    ヒント: `List!`は`push!`メソッドを持っています、詳しくは https://erg-lang.github.io/docs/prelude/List!/##push! を参照してください
    ```

## Requirements

[Python3 (3.11~3.15)](https://www.python.org/)インタープリタがインストールされている必要があります。すでにインストールされているならセットアップは不要です。

REPLでペースト機能を利用したい場合は`xsel`をインストールしてください(WSLでは必要ありません)

## インストール

ErgはPythonバイトコードにコンパイルされるため、どの方法でインストールする場合もPython 3.11以上のインタープリタが必要です。

### インストーラ(推奨)

LinuxとmacOS:

```sh
curl -fsSL https://raw.githubusercontent.com/erg-lang/erg/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/erg-lang/erg/main/install.ps1 | iex
```

最新の[リリース](https://github.com/erg-lang/erg/releases)を`~/.erg`に展開し、`PATH`に追加すべき行を表示します。Rustツールチェーンは不要です。`ERG_INSTALL_DIR`で場所を、`ERG_VERSION`(例: `0.6.53`)でバージョンを指定できます。

### cargo-binstallによるインストール

```sh
cargo binstall erg
```

ビルドせずに同じリリースバイナリを取得し、cargoが実行ファイルを置く場所に配置します。実行ファイルが標準ライブラリを内部に持っているので、他に何も配置する必要はありません。

### ビルド済みバイナリを手動でインストール

各[リリース](https://github.com/erg-lang/erg/releases)に Linux (x86_64, aarch64, armv7)、macOS (x86_64, aarch64)、Windows (x86_64, i686) 向けのバイナリが添付されています。

```sh
curl -LO https://github.com/erg-lang/erg/releases/latest/download/erg-x86_64-unknown-linux-gnu.tar.gz
tar xzf erg-x86_64-unknown-linux-gnu.tar.gz
./erg --version
```

アーカイブには`erg`実行ファイルと標準ライブラリ(`lib`)が並んで入っています。`erg`はライブラリを次の順で探します: `ERG_PATH`、実行ファイルの隣か1つ上(`<prefix>/bin/erg`と`<prefix>/lib`の形でも動きます)、最後に実行ファイル自身が持つコピー(`~/.erg/dist`に展開されます)。つまり実行ファイル単体で動きます。`lib`を一緒に移動するのは、ライブラリを書き換えたいときだけで構いません。(この節が書かれる前のリリースは`ERG_PATH`しか見ないので、その場合は指定が必要です。)

### cargo(Rustパッケージマネージャ)によるインストール

```sh
cargo install erg
```

### ソースコードからのビルド

ソースコードからのビルドにはRustツールチェインが必要です。

```sh
git clone https://github.com/erg-lang/erg.git
cd erg
cargo build --release
```

### Nixによるビルド

[Nix](https://nixos.org/)をインストールしているなら，次のコマンドでプロジェクト直下の`result/bin/erg`にバイナリが生成されます．

```sh
git clone https://github.com/erg-lang/erg.git
cd erg
nix-build
```

[Nix Flakes](https://wiki.nixos.org/wiki/Flakes)を有効化している場合は次のコマンドでも良いです.

```sh
git clone https://github.com/erg-lang/erg.git
cd erg
nix build
```

### フラグ

`--features`フラグを有効化することで、インストールとビルドをカスタマイズできます。

* もしエラーメッセージの言語を変えるには`--features {language}`というオプションを使用します。

```sh
cargo install erg --features japanese
cargo install erg --features simplified_chinese
cargo install erg --features traditional_chinese
```

さらに多くの言語に対応する予定です。(翻訳者を募集しています。ぜひ[翻訳プロジェクト](./doc/JA/dev_guide/i18n_messages.md)に参加してください)。

その他のフラグ

* ELS (Erg Language Server) を有効にする
  * `--features els`
* デバッグモード (コントリビューター向け)
  * `--features debug`
* REPLの履歴機能やペースト機能を有効にする
  * `--features full-repl`
* エラー表示などの見栄えを良くする
  * `--features unicode`と`--features pretty`
* 全機能を有効にする (開発者用機能を除く)
  * `--features full`
* その他のフラグ・エイリアスは[こちら](https://github.com/erg-lang/erg/blob/main/.cargo/config.toml)をご覧ください。

## 使い方

ファイルを実行すると、Pythonバイトコードにコンパイルされてから実行されます。

```sh
erg examples/helloworld.er   # コンパイルして実行
erg -c "print! 1 + 1"        # ワンライナーを実行
erg                          # REPLを起動
```

出力は通常の`.pyc`なので、`python examples/helloworld.pyc`とすれば、Ergの無い環境でも同じ
プログラムが動きます。

コンパイラの各段階はサブコマンドとしても使えます。

| コマンド | 内容 |
| -------- | ---- |
| `erg run <file>` | コンパイルして実行。デフォルトなので名前は省略可 |
| `erg check <file>` | 型・副作用・所有権の検査を行う。`.pyc`は出力しない |
| `erg compile <file>` | `<file>.pyc`を出力して終了 |
| `erg transpile <file>` | バイトコードの代わりにPythonスクリプトを出力（未対応の機能あり） |
| `erg lint <file>` | 未使用変数などを報告 |
| `erg fmt <file>` | その場で整形。`--stdout`と`--check`はファイルを書き換えない |
| `erg read <file>.pyc` | バイトコードを逆アセンブル |
| `erg server` | 言語サーバーを起動（`--features els`が必要） |
| `erg pack` | パッケージマネージャを実行（[poise](https://github.com/erg-lang/poise)のインストールが必要） |
| `erg lex` / `parse` / `desugar` / `typecheck` | 中間結果を表示（コンパイラのデバッグ用） |

`erg`はビルド時に検出したインタプリタを対象にします。別のものを対象にするには`--py-command`で
指定します。バイトコードはそのインタプリタのバージョン向けに出力されます。

```sh
erg --py-command python3.12 examples/helloworld.er
```

オプションはファイルパスより前に置きます。パス以降はプログラムへの引数として渡されます。
すべてのオプションは[doc/JA/command_options.md](./doc/JA/command_options.md)にあります。

## エディタサポート

Erg言語サーバーELSはこのリポジトリに含まれており、`els`フィーチャを有効にすると`erg`に
組み込まれます。配布されているバイナリはすべて有効な状態でビルドされています。

```sh
cargo install erg --features els   # 自分でビルドする場合のみ必要
erg server                         # エディタが起動するコマンド。標準入出力でLSPを話す
```

補完、診断、ホバー、定義ジャンプ、参照検索、リネーム、インレイヒント、コードアクション、
呼び出し階層、フォーマットに対応しています。全機能は[crates/els/README.md](./crates/els/README.md)にあります。

VS Codeでは[vscode-erg](https://github.com/erg-lang/vscode-erg)がシンタックスハイライトを
追加し、サーバーの起動も行います。他のLSPクライアントでも`erg server`を実行すれば使えます。

## ドキュメント

| 場所 | 内容 |
| ---- | ---- |
| [Erg Book](https://erg-lang.org/the-erg-book/JA/) | 言語の解説（[ソース](./doc/JA/syntax/00_basic.md)） |
| [APIリファレンス](./doc/JA/API/index.md) | 組み込み型と標準ライブラリ |
| [Pythonからの移行](./doc/JA/migration_from_py.md) | 何が変わり、何が変わらないか |
| [コマンドラインオプション](./doc/JA/command_options.md) | 全サブコマンドとフラグ |
| [ツール](./doc/JA/tools/index.md) | REPL、フォーマッタ、パッケージマネージャ、テスト |
| [FAQ](./doc/JA/faq_general.md) | 一般、[文法](./doc/JA/faq_syntax.md)、[技術](./doc/JA/faq_technical.md) |
| [開発者ガイド](./doc/JA/dev_guide/README.md) | コンパイラの内部構造と開発方法 |
| [プレイグラウンド](https://erg-lang.org/web-ide/) | インストール不要、ブラウザでErgを試す |

機能ごとの短いプログラムが[examples/](./examples)にあり、実装状況は[TODO.md](./TODO.md)で
追えます。

## コントリビューション

コントリビューション(プロジェクトへの貢献、協力)はいつでも歓迎しています！始めたい方は[こちら](https://github.com/erg-lang/erg/blob/main/doc/CONTRIBUTING/CONTRIBUTING_JA.md)をお読みください。

何かわからないことがあれば、[Discordチャンネル](https://discord.gg/zfAAUbgGr4)で気軽に質問してください。

## License

[assets](./assets)、および[doc](./doc)内のすべてのファイルは、[CC-BY-4.0](./doc/LICENSE)でライセンスされています。残りのファイルは、[Apache License 2.0](./LICENSE-APACHE) + [MIT License](./LICENSE-MIT) でライセンスされています。

サードパーティーの依存ライブラリのクレジットについては、[THIRD_PARTY_CREDITS.md](./THIRD_PARTY_CREDITS.md) (英語) をご覧ください。
