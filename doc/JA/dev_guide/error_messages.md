# エラーメッセージの作り方

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3Ddoc/EN/dev_guide/error_messages.md%26commit_hash%3Da02418795ec1f9d98759c9d8d54ab74f84aae528)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=doc/EN/dev_guide/error_messages.md&commit_hash=a02418795ec1f9d98759c9d8d54ab74f84aae528)

このページは、コンパイラのメッセージを直したい人、新しく足したい人のためのものです。
メッセージが何からできているか、それぞれの部分がコードのどこから来るか、良いメッセージとは
何かを説明します。[errors.md](../compiler/errors.md)はその反対側、つまりメッセージを
受け取る人にとっての意味を説明しています。

## メッセージの構成

```console
Error[#3270]: File a.er, line 2, <module>            <- ヘッダ

2 | print! f("a")                                     <- コード
  :          ---                                      <- ポインタ
  :            |- 予期した型: Int                     <- サブメッセージ
  :            |- 与えられた型: Str (値は"a")
  :            `- ...                                 <- ヒント(必ず最後)

TypeError: f::x(1番目の引数)の型が違います           <- 種類とメインメッセージ
```

| 部分 | 型 | 補足 |
| --- | --- | --- |
| 全体 | `ErrorCore` (erg_common/error.rs) | `sub_messages`, `main_message`, `errno`, `kind`, `loc` |
| ポインタ、サブメッセージ、ヒント | `SubMessage` | エラーが指す場所1つにつき1つ。1つのエラーが複数持つこともある |
| 種類 | `ErrorKind` | `TypeError`, `NameError`など。Pythonに同じものがあればその名前に従う |
| ファイル、`<module>::f` | `CompileError` (erg_compiler/error/mod.rs) | coreに`Input`と`caused_by`(エラーが見つかったスコープ)を足したもの |

`TyCheckError`, `LowerError`, `EvalError`, `EffectError`, `OwnershipError`はすべて同じ型
`CompileError`の別名で、名前はどのフェーズが報告しているかを表すだけです。パーサーには
専用の`ParseError`(erg_parser/error.rs)があり、これはcoreだけです。パーサーはまだスコープを
知らないからです。

ヘッダの番号(`errno`)は、エラーを作った場所の`line!()`です。安定したエラーコードではなく、
ユーザーには意味がありません。しかし、同じコンストラクタが20箇所から呼ばれているとき、
開発者にはどこを見ればよいかが分かります。`#3270`は、それを呼んでいるファイルのどれかの
3265行目です。

## メッセージはどこに書かれているか

メッセージの文章は、エラーを見つけた場所には書かれていません。エラーの種類ごとに、
事実を受け取ってエラーを返すコンストラクタがあります。

```rust
// crates/erg_compiler/error/lower.rs
pub fn reassign_error(input: Input, errno: usize, loc: Location, caused_by: String, name: &str) -> Self
```

```rust
// 見つける側 (crates/erg_compiler/context/register.rs)
Err(TyCheckErrors::from(TyCheckError::reassign_error(
    self.cfg.input.clone(),
    line!() as usize,
    ident.loc(),
    self.caused_by(),
    ident.inspect(),
)))
```

| ファイル | 扱うエラー |
| --- | --- |
| crates/erg_parser/error.rs | 字句解析器とパーサー |
| crates/erg_compiler/error/lower.rs | 名前、属性、定義、インポート、可視性 |
| crates/erg_compiler/error/tycheck.rs | 型: 不一致、引数、部分型、トレイト |
| crates/erg_compiler/error/eval.rs | コンパイル時評価 |
| crates/erg_compiler/error/mod.rs | 副作用、所有権、および他のファイルが共有するヘルパー |
| crates/erg_compiler/context/hint.rs | 型検査器でないと導けないヒント |

つまり、メッセージの言い回しを変えるにはコンストラクタを探し(`/error-msg <文章>`が
検索してくれます)、いつ発生するかを変えるにはコンストラクタの呼び出し元を探します。

## 4つの言語

どの文も4回書かれています。言語は実行時ではなく、コンパイラをビルドするときに
選ばれます(`--features japanese`)。

```rust
switch_lang!(
    "japanese" => format!("{found}という変数は定義されていません"),
    "simplified_chinese" => format!("{found}未定义"),
    "traditional_chinese" => format!("{found}未定義"),
    "english" => format!("{found} is not defined"),
)
```

英語は最後に書き、テストが見るのも英語です。英語だけで追加したメッセージは、他の3言語では
コンパイルが通りません。それが狙いです。コミットの前に`cargo check --features japanese`
(および`simplified_chinese`, `traditional_chinese`)を実行してください。
[i18n_messages.md](./i18n_messages.md)を参照してください。

## 良いメッセージが伝えること

メッセージは3つの問いに答えます。重要な順に:

1. **どこで。** ポインタが何に下線を引くかは`loc`で決まります。間違っている部分のうち
   いちばん小さいものを指します。呼び出しではなく引数を。
2. **何が。** メインメッセージは、ユーザーの言葉で事実を述べます。`fは引数を1個取ります`で
   あって、`subr.non_default_params.len() < pos_args.len()`ではありません。ものの名前は
   ソースに書かれた通りに: `C.new`であって、型の付いたHIRノードではありません
   (context/inquire.rsの`callee_name`がこれをします)。
3. **代わりに何を書けばよいか。** コンパイラに分かる場合に限ります。これがヒントです。

ここから導かれる規則:

* **メインメッセージは事実、ヒントは助言。** 指している場所についての事実で、どちらでもない
  もの(呼び出し先のシグネチャなど)は*注記*です。`err.core.push_note(...)`は、ヒントの場所を
  奪わずに、ポインタの下にそれを置きます。
* **ヒントはコードを見せる。** バッククォートで囲み、そのまま打てば動くコードにします。
  ヒントが勧めるコードはすべて`tests/should_ok/foreign_keyword.er`で実行されています。
  追加したらそこにも足してください。コンパイルできないヒントは、コンパイラの権威を背に、
  読む人を間違った方向へ送り出します。
* **`did_you_mean`を使う**(erg_common/error.rs)。「Xと書いたが、Yならある」の場合です。
  翻訳は1箇所で済み、どこでも同じ見た目になります。
* **型は読まれる形で見せる。** error/mod.rsに3つのヘルパーがあります。
  * `describe_found_type`: リテラルは自分専用の型を持ちます(`"a"`は`{"a"}`)。そのまま出すと
    `予期した型: Int, 与えられた型: {"a"}`は何か特殊なものに見えます。`Str (値は"a")`が事実です。
  * `Type::into_readable`: 推論途中の型は上限と下限の組で、`Nat..Obj`(少なくとも`Nat`、
    多くとも何でも)は`Nat`と読むものです。
  * `type_name`: コンパイル中のファイルのクラスは、正式には`<module>::C`ですが、
    読む人にとっては`C`です。
* **1つの間違いに1つのエラー。** `def f(x):`は、`def`, `f`, `x`の3つが未定義の名前であっても、
  間違いとしては1つです。あるエラーから後続のエラーが確実に出ると分かるなら、後続は
  報告しません(`lower_call`は、`foreign_keyword_hint`が知っている呼び出し先で止まります)。
* **黙って推測しない。** ヒントが推測なら、疑問形で言います(`…ではありませんか?`)。
* **コストのかかるヒントは省く。** `cfg.fast_error_report`が立っているとき(言語サーバーは
  キー入力のたびにエラーを求めます)は、検索の前にそれを確かめます。

## よくある間違いにヒントを足す: 実例

`x = 1`の後の`x = 2`は、以前は`変数xに複数回代入することはできません`としか言いませんでした。
正しいのですが、読んだ人は元の場所から一歩も進めません。これを書いた人は`x`を変えたいので
あって、メッセージはその方法を教えていません。

1. 再現してヘッダを読みます。`Error[#2921]`なので、コンストラクタを呼んでいるファイルの
   2921行目です。メインメッセージからは、error/lower.rsの`reassign_error`にたどり着きます。
2. コンストラクタはサブメッセージを`SubMessage::only_loc(loc)`で作っていました。ポインタだけで
   他に何もありません。これを`SubMessage::ambiguous_new(loc, vec![], Some(hint))`に変えます。
3. ヒントを4言語で書きます。なぜか(変数は変わらない)と、何を書くか
   (`x = !0`, `x.update! n -> n + 1`)を述べます。
4. 勧めたコードを`tests/should_ok/foreign_keyword.er`に入れ、間違いの方は`tests/should_err/`の
   ファイルに入れて、ヒントを期待するテストを書きます。

   ```rust
   #[test]
   fn exec_foreign_keyword_err() -> Result<(), ()> {
       expect_error_hints(
           "tests/should_err/foreign_keyword.er",
           vec![Some("..."), None],
       )
   }
   ```

   `expect_error_hints`(tests/common/mod.rs)は、エラーの数と、それぞれのヒントを順番に確かめます。
   `expect_error_location_and_msg`は、エラーが指す場所とメインメッセージを確かめます。
   比較の前にスタイル(色)は取り除かれます。
5. `cargo check --features japanese`、続けて残りの2言語。
6. 初学者が出会うものなら、[errors.md](../compiler/errors.md)にその例を足します。

## エラーが、作られる場所で見つからないとき

型検査器が「何かがおかしい」と知るのは、ユーザーが直すべき場所から遠く離れたところで
あることがよくあります。`1 + "a"`は、`+`の型変数の単一化の中で失敗します。そこから出てくるのは
「`Str`は`Nat`の上位型ではない」で、正しいけれど役に立ちません。文脈を知っている呼び出し元が
これを書き直します。`substitute_pos_arg`(context/inquire.rs)は`sub_unify`のエラーを捕まえて、
呼び出し先・仮引数・実引数の名前を挙げた`type_mismatch_error`を作ります。メッセージが
曖昧なときは、ユーザーが何を書いたかを知っているいちばん近い呼び出し元を探し、
そこでエラーを作ってください。
