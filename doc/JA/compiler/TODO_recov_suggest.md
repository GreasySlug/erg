# Error recovery suggestions

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3Ddoc/EN/compiler/TODO_recov_suggest.md%26commit_hash%3Dd15cbbf7b33df0f78a575cff9679d84c36ea3ab1)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=doc/EN/compiler/TODO_recov_suggest.md&commit_hash=d15cbbf7b33df0f78a575cff9679d84c36ea3ab1)

実装済み。エラーのヒントが本来書きたかったであろうものを示す(「`...`ではありませんか?」):

* `1 or 2`, `1 and 2` => `{1, 2}`
* `U = Inherit T` (`T`はトレイト) => 「`T`はトレイトです。クラスはトレイトを継承するのではなく実装します (`U = Class {...}, Impl := T`)」。`U = Inherit C` (`C`は`@Inheritable`のないクラス) => 「`C`の定義に`@Inheritable`デコレータを付けてください」
* `Int and Str` => 「`Int and Str`は`Never`です: `Int`でも`Str`でもある値はありません」、`Int or Str`?
* `: [1, 2]` => `: {1, 2}`
* `: [Int, 2]` => `: [Int; 2]` (`[Int]` => `[Int; _]`、`[Int, Str]` => `(Int, Str)`も)
* `[Int; Str]` => 「リスト型の長さは自然数でなければなりませんが、`Str`は型です」: `(Int, Str)` (タプル) または `{Int: Str}` (辞書)
* `{x: Int}` => `{x = Int}`
* `{x = Int}!` => `{x = Int!}` (`[Int; 2]!` => `[Int!; 2]`も)
* `x: 1` => `{1}`、`x: None` => `NoneType`
* 不変クラス`C`のメソッドの`ref! self` => 「型を`C!`にしてください」

該当なし:

* `ref! immut_expr` => `ref! !immut_expr`? (`ref!`式は存在しない。`ref!`はメソッドシグネチャの`self`に付くだけで、それは上の項目)
