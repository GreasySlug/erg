# Ergコンパイラのエラー

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3Ddoc/EN/compiler/errors.md%26commit_hash%3Da02418795ec1f9d98759c9d8d54ab74f84aae528)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=doc/EN/compiler/errors.md&commit_hash=a02418795ec1f9d98759c9d8d54ab74f84aae528)

このページでは、コンパイラの報告の読み方と、エラーの種類ごとの意味を説明します。
それぞれ、エラーになるコードと直したコードを並べています。
載せているメッセージは、日本語でビルドしたコンパイラ(`--features japanese`、
[ビルド機能](../dev_guide/build_features.md)を参照)が実際に出力するものです。

メッセージを直したい、追加したいという場合は
[エラーメッセージの作り方](../dev_guide/error_messages.md)を見てください。

## メッセージの読み方

```python
add(a: Int, b: Int) = a + b
print! add(1, "a")
```

```console
Error[#3270]: File read.er, line 2, <module>

2 | print! add(1, "a")
  :               ---
  :                 |- 予期した型: Int
  :                 `- 与えられた型: Str (値は"a")

TypeError: add::b(2番目の引数)の型が違います
```

下から読みます。

* **最後の行**が、エラーの種類(`TypeError`)と、何が問題なのかを1文で述べたものです。
  `add::b`は「`add`の`b`」という意味です。
* **コードとその下の`-`の列**が場所です。コンパイラは、間違っている部分のうち
  いちばん小さい範囲に下線を引きます。ここでは呼び出し全体ではなく引数です。
* **`|-`で始まる行**は、その場所についての事実です。
* **`` `- ``で始まる行**(コードの下の最後の行)は、上の行と組になっていれば同じく事実
  (「予期した型」と「与えられた型」は2つで1組)、そうでなければ*ヒント*です。
  ヒントは、コンパイラが推測した「本当に書きたかったもの」や、代わりに書くべきものを
  示します。ヒントに出てくるコードは、そのまま書けば動くコードです。
* **最初の行**は場所をもう一度、ツール向けに示したものです。ファイル、行、そしてスコープ
  (`<module>`はファイルのトップレベル、`<module>::f`は`f`の中)。`Error`の後の番号は、
  そのエラーを報告したコンパイラ内の箇所を表します。コンパイラのバグを報告するときに
  添えてください。それ以外では無視して構いません。

エラーの順番について2点。

* 構文エラーは単独で報告されます。ファイルが読めないうちは他の検査ができないので、
  直してからもう一度コンパイルすると残りが出てきます。
* それ以外は、最初のエラーから直してください。後ろのエラーは最初のエラーの結果で
  あることがよくあります。

## 型の表示

たいていのメッセージには型が出てきます。初めて見ると戸惑うものをまとめます。

| メッセージ中の表記 | 意味 |
| --- | --- |
| `Str (値は"a")` | `Str`であり、しかもどの値かをコンパイラが知っている。リテラルはそれ自身の型を持ち、`{"a"}`と書く(値が`"a"`だけの型) |
| `{1, 2, 3}` | *列挙型*。これらの値のどれか。`[1, 2, 3]`の型は`List({1, 2, 3}, 3)` |
| `List(Int, 3)` | `[Int; 3]`の正式な書き方。`Int`が3個のリスト |
| `Nat` | 負でない`Int`。`1`は`Nat`、`-1`は`Nat`ではない |
| `Int!` | 可変な`Int`。作った後で変更できるオブジェクト(`!1`) |
| `() -> Int` | 引数を取らず`Int`を返す関数(`=>`ならプロシージャ) |
| `Int or NoneType` | どちらか |
| `?T`, `?123` | まだ分かっていない型 |
| `Nat..Int` | 推論の途中の型。少なくとも`Nat`、多くとも`Int` |

リテラルが自分専用の型を持つおかげで、要素が3個のリストに対する`xs[3]`を、
プログラムを動かす前に報告できます。[篩型](../syntax/type/12_refinement.md)を参照してください。

## Pythonから来た人へ

ErgはPythonに似ていますが、つい書いてしまうもののいくつかは存在しません。
それらはErgではキーワードではないので、コンパイラには未定義の名前に見えます。
そのとき、Ergでの書き方を案内します。

```python
def double(x):
    return x * 2
```

```console
Error[#1447]: File name1.er, line 1, <module>

1 | def double(x):
  : ---
  :   `- Ergに`def`はありません。関数は`f x = x + 1`のように定義します（副作用を持つプロシージャは`p! x = ...`）

NameError: defという変数は定義されていません
```

| Python | Erg |
| --- | --- |
| `def f(x): return x + 1` | `f x = x + 1`。`return`はない。ブロックの値は最後の式の値 |
| `def p(x): print(x)` | `p! x = print! x`。副作用を持つものは*プロシージャ*で、名前が`!`で終わる |
| `lambda x: x + 1` | `x -> x + 1` |
| `class C: ...` | `C = Class {x = Int}` |
| `if c: a` `else: b` | `if c, do a, do b`。分岐はブロックで、`do`がブロックを作る。副作用があるなら`if! c, do! a, do! b` |
| `elif`, `match` | `match x:`と書き、次の行から`パターン -> 値`を1行ずつ |
| `for x in xs:` | `for! xs, x =>`と書き、本体を次の行から字下げ |
| `while c:` | `while! do! c, do!:`と書き、本体を次の行から字下げ |
| `break`, `continue` | ない。ループを続ける条件を`while!`の条件に書く |
| `pass` | `None` |
| `x = 1`の後に`x = 2` | 変数は変わらない。`x = !1`として`x.update! n -> n + 1` |
| `x += 1` | `x = !0`として`x.update! n -> n + 1`(または`x.inc!()`) |
| `obj.attr = v` | 属性を可変型(`Int!`)にして`obj.attr.update! _ -> v` |
| `xs[0] = v` | `xs = ![1, 2]`として`xs.update_nth! 0, _ -> v` |
| `len(xs)` | 同じ。Ergでも`len`はメソッドではなく関数 |
| `'text'` | `"text"`。`'...'`は文字列ではなく、どんな文字でも使える名前 |
| `try` / `except` / `raise` | エラーは値(`Result`)で、`?`で呼び出し元に渡す。`panic "..."`はプログラムを止める |
| `from m import a` | `{a;} = import "m"`(Pythonのモジュールは`pyimport`) |
| `None`, `True`, `False` | 同じ |

[PythonからErgへの移行に関するTips](../migration_from_py.md)も参照してください。

## エラー

### SyntaxError

ファイルをErgとして読めません。単独で報告されます(上記)。

```python
count = !0
count += 1
```

```console
Error[#1415]: File syn1.er, line 2,

2 | count += 1
  :       --
  :        `- 変数に再代入することはできません。オブジェクトを可変にして（`count = !0`）、`count.update! n -> n + 1`のようにその場で更新します

SyntaxError: Ergに`+=`はありません
```

```python
count = !0
count.update! n -> n + 1
```

始めたばかりのときによく出るもの:

| メッセージ | 原因 |
| --- | --- |
| ``Ergに`+=`はありません`` | 複合代入(`+=`, `-=`, `*=`など) |
| `属性に代入することはできません` / `要素に…` | `obj.x = 1`, `xs[0] = 1`。`=`は変数を定義するもので、オブジェクトを書き換えない |
| `文字列が閉じられていません` | 閉じる`"`がない。複数行の文字列は`"""`で囲む |
| `予期しないインデントです` | 行が字下げされているが、前の行がブロックを始めていない(`=`, `->`, `=>`, `:`で終わっていない) |
| `インデントが不正です` | 行の字下げが元のブロックより浅く、外側のどのブロックとも揃っていない |
| `…が)で閉じられていません` | `)`, `]`, `}`が足りない |
| `不正な構文です` | それ以外。下線の部分を見る |

### NameError

定義されていない名前、少なくともその場所では定義されていない名前を使っています。

```python
total = 10
print! totl
```

```console
Error[#1447]: File name2.er, line 2, <module>

2 | print! totl
  :        ----
  :           `- `total`ではありませんか?

NameError: totlという変数は定義されていません
```

綴り間違い以外の原因:

* 他の言語のキーワード。[Pythonから来た人へ](#pythonから来た人へ)を参照。
* プロシージャを`!`なしで呼んだ。`!`は名前の一部で、`greet!`と`greet`は別の名前です。

  ```python
  greet!() =
      print! "hi"
  greet() # NameError: greetという変数は定義されていません。`greet!`ではありませんか?
  ```

* 定義している行より上で変数を使った。この場合はそう言われます。

  ```python
  i = 0
  f x =
      y = i + x # NameError: 定義(4行目)より前でiを参照することは出来ません
      i = 1
      y + i
  ```

  `y = i + x`の`i`は外側の`i`ではなく、2行下で定義している`f`の`i`です。1つのスコープの
  中で、名前は1つのものしか指しません。一方、関数は自分より下で定義される関数を呼べます。
  呼ばれるまで実行されないからです。

  ```python
  f() = g()
  g() = 1
  ```

* 別のスコープの変数。ブロックの中で定義した変数は、ブロックと一緒に終わります。

### AttributeError

オブジェクトにその名前の属性(メソッド)がありません。

```python
xs = [1, 2, 3]
print! xs.len()
print! "abc".uper()
```

```console
Error[#2078]: File attr1.er, line 2, <module>

2 | print! xs.len()
  :           ---
  :             `- `len`はメソッドではなく関数です。`len(...)`と書きます

AttributeError: List(Nat, 3)型オブジェクトにlenという属性はありません

Error[#2078]: File attr1.er, line 3, <module>

3 | print! "abc".uper()
  :              ----
  :                 `- `upper`ではありませんか?

AttributeError: Str型オブジェクトにuperという属性はありません
```

メッセージには、属性を探した先の型が出ます。まずそれを確かめてください。思っていた型と
違うなら、間違いはもっと前にあります。

`型の分からないオブジェクトの属性fooは参照できません`は、型のない引数の場合です。
`f x = x.foo`では`x`について何も分かりません。`f(x: C) = x.foo`のように型を書きます。

オブジェクトを変更するメソッドは名前に`!`が付き(`xs.push! 1`)、可変型にしかありません
(`xs = ![1, 2]`)。

### TypeError

ある型の値を、別の型が必要な場所で使っています。いちばんよくある形:

```python
n: Nat = -1
```

```console
Error[#0040]: File type1.er, line 1, <module>::n

1 | n: Nat = -1
  : ------
  :      |- 予期した型: Nat
  :      `- 与えられた型: Int (値は-1)

TypeError: nの型が違います
```

「予期した型」はその場所が要求する型(型指定、仮引数)、「与えられた型」は式の型です。

**引数の数。** コードの下の行は、呼び出し先のシグネチャです。

```python
add(a: Int, b: Int) = a + b
print! add(1)
print! add(1, 2, 3)
```

```console
Error[#2999]: File type2.er, line 2, <module>

2 | print! add(1)
  :        ---
  :          `- add: (a: Int, b: Int) -> Int

TypeError: addに渡された引数が1個足りません
不足している引数: b (2番目の引数)

Error[#3186]: File type2.er, line 3, <module>

3 | print! add(1, 2, 3)
  :        ---
  :          `- add: (a: Int, b: Int) -> Int

TypeError: addに渡された引数が多すぎます: 受け取れる引数は2個ですが、3個渡されています
```

**ブロックになっていない分岐。** `if`, `for!`, `while!`, `match`は文ではなく関数です。
実行するかもしれないし、しないかもしれない部分は、必要なときにだけ評価されるように、
関数として渡します。

```python
x = 1
s = if x == 1, "one", "other"
```

```console
Error[#3270]: File type3.er, line 2, <module>::s

2 | s = if x == 1, "one", "other"
  :                -----
  :                    |- 予期した型: () -> Obj
  :                    |- 与えられた型: Str (値は"one")
  :                    `- この引数はブロックで、引数を取らない関数として渡します（必要になるまで評価されません）。`do 1`のように書いてください。複数行なら`do:`と書き、次の行から字下げして続けます

TypeError: if::then(2番目の引数)の型が違います
```

```python
s = if x == 1, do "one", do "other"
```

**演算子。** 演算子は`lhs`と`rhs`の2つの引数を取る関数です。

```console
1 | print! 1 + "a"
  :            ---
  :              |- 予期した型: Nat
  :              `- 与えられた型: Str (値は"a")

TypeError: `+`::rhs(2番目の引数)の型が違います
```

### AssignError

すでに定義されている変数を、もう一度定義しています。

```python
x = 1
x = 2
```

```console
Error[#2919]: File assign1.er, line 2, <module>

2 | x = 2
  : -
  : `- 変数の値は定義した後で変えられません。別の名前を使うか、後から変更するオブジェクトにしてください（`x = !0`と定義し、`x.update! n -> n + 1`で更新）

AssignError: 変数xに複数回代入することはできません
```

`=`は代入ではなく定義です。値に名前を、1度だけ付けます。変わるのは変数ではなく
オブジェクトで、それも可変なもの(`!`)に限ります。

```python
x = !1
x.update! n -> n + 1
```

### IndexError, KeyError

存在しないとコンパイラに分かる添字やキーを使っています。これらが実行時ではなく
コンパイル時に報告されるのは、リストのリテラルの型が長さを、辞書のリテラルの型が
キーを持っているからです。

```python
xs = [1, 2, 3]
print! xs[3]
d = {"a": 1}
print! d["b"]
```

```console
IndexError: 添字3は範囲外です: 要素は3個なので、使える添字は0から2までです

KeyError: この辞書にキー"b"はありません（キーは"a"）
```

### HasEffect

副作用を起こしてはいけない場所(関数、不変クラスのメソッド)で副作用を起こしています。
出力、入力の読み取り、可変オブジェクトの変更は副作用です。

```python
log x =
    print! x
    x
```

```console
Error[#0404]: File eff1.er, line 2, <module>::log

2 |     print! x
  :     --------
  :            `- 関数は副作用を起こせません。意図したものなら、名前に`!`を付けてプロシージャにしてください（`log! x = ...`）。ブロックでは`do`と`->`の代わりに`do!`と`=>`を使います

HasEffect: この式には副作用があります
```

```python
log! x =
    print! x
    x
```

*関数*(`f`, `->`, `do`)は同じ引数に対して同じ値を返し、他には何もしません。
*プロシージャ*(`f!`, `=>`, `do!`)は何をしても構いません。プロシージャは関数を呼べますが、
逆はできないので、`!`は呼び出し元へ広がっていきます。これは意図されたもので、
名前を見るだけで「何かが起きる」と分かるようにするためです。
[副作用](../syntax/07_side_effect.md)を参照してください。

### MoveError

可変オブジェクトを、すでにそれを手放した名前で使っています。

```python
v = ![1]
w = v
v.push! 2
```

```console
Error[#0534]: File move1.er, line 3, ::move1.er

3 | v.push! 2
  : -
  : `- 可変オブジェクトの所有者は1つだけです。別の変数に代入したり引数として渡したりすると所有権が移り、元の名前は使えなくなります。移動先を使うか、コピーを渡してください（リスト・集合・辞書なら`v.copy()`）

MoveError: vは2行目ですでに移動されています
```

`w = v`は、リストに2つ目の名前を付けるのではなく、リストを`w`に渡します。
それ以降は`w`を使うか、コピーを渡してください(`w = v.copy()`)。
[所有権](../syntax/20_ownership.md)を参照してください。

### VisibilityError

属性を、それが見える範囲の外から使っています。

```python
C = Class {x = Int}
c = C.new {x = 1}
print! c.x
```

```console
Error[#2248]: File vis1.er, line 3, <module>::C

3 | print! c.x
  :          -
  :          `- 名前の前に`.`を付けて定義すると外から参照できます（`.x`）。定義したクラスの中からは`self::x`で参照できます

VisibilityError: xは非公開変数です
```

先頭に`.`を付けずに定義したものは非公開です。`{x = Int}`は非公開の属性、`{.x = Int}`は
公開の属性です。モジュールの変数も同じです。[可視性](../syntax/21_visibility.md)を参照してください。

### ImportError

モジュールが見つからないか、インポートに失敗しました。Pythonのモジュールには`pyimport`を使います。

### CyclicError

可変オブジェクトが、直接または他のオブジェクトを介して、自分自身を含んでいます。
このような循環は解放できません。

```python
a as List!(Obj, _) = ![]
a.push! a
```

```console
CyclicError: 循環参照が検出されました: a → a
```

### RecursionError

完成するのに自分自身が必要な定義です。

```python
C = Class D
D = Class C
```

```console
RecursionError: 循環定義が検出されました: D -> C -> D
```

コンテナの中で自分自身を参照する型は問題ありません。コンテナは空にできるからです:
`Node = Class {next = Node or NoneType}`

### InheritanceError

継承できないものを継承しています。`@Inheritable`でないクラスや、トレイト
(トレイトは継承するものではなく実装するものです)。

### NotConstExpr

コンパイル時に値が分かっている必要のある場所(型引数、定数)に、そうでない値を渡しています。

### FeatureError

正式に提供されていない試験的機能を検出した際に発生します。

### CompilerSystemError

コンパイラ内部でエラーが起きた際に発生します。これはあなたのプログラムではなく
コンパイラのバグです。メッセージを添えて[報告](https://github.com/erg-lang/erg/issues)してください。

### 定義されているが発生しない種類

`ErrorKind`には、コンパイラが使っているより多くの名前があります。以下を探している場合、
その状況は別の種類として報告されます。

| 発生しない | 報告される種類 |
| --- | --- |
| `PurityError` | `HasEffect` |
| `BorrowError` | `MoveError` |
| `UnboundLocalError` | `NameError`(`定義…より前で…を参照することは出来ません`) |
| `IndentationError`, `TabError`, `PatternError` | `SyntaxError` |

## 警告

警告が出てもコンパイルは止まりません。

### UnusedWarning

変数、または式の値が、どこでも使われていません。

```console
Warning[#0197]: File warn1.er, line 1, <module>

1 | x = 1
  : -

UnusedWarning: xは使用されていません
```

### SyntaxWarning

文法的には問題のないが、冗長だったり一般的でないコードを検出した際に発生します(不要な`()`など)。

```python
if (True): # SyntaxWarning: unnecessary parentheses
    ...
```

### DeprecationWarning

参照したオブジェクトが非推奨である場合に発生します。
(開発者はこのWarningを発生させる際、必ず代替手段をHintとして提示してください)

### FutureWarning

将来的に問題を起こしそうなコードを検出した際に発生します。
このWarningはバージョンの互換性(ライブラリ含む)や文法・APIの変更によって生じます。
