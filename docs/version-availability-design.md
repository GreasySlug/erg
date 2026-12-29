# `.d.er` のバージョン注釈 `@since` / `@until` 設計書

状態: 段階 1 は実装済み(`crates/erg_compiler/availability.rs`、テストは `tests/version_availability.rs`)。
段階 2 も実装済み(`crates/erg_pydecl/src/version.rs`)。段階 3 も実装済み(`availability.rs` の `version_condition`)。段階 4 は未着手

## ゴール

対象の Python に存在しない API を使ったら、実行する前にコンパイラが知らせる。

現状、`queue.ShutDown`(3.13 で追加)は、3.12 を対象にしても `--mode check` を通り、
実行時に `AttributeError` になる。`.d.er` にはバージョン情報がコメントでしか書かれていない。

## 仕様

```python
@since("3.13")
.ShutDown: ClassType
.ShutDown <: Exception

@until("3.12")
.makeSuite: (ClassType, prefix := Str) -> .suite.TestSuite!

.Queue!.
    qsize: (self: Ref Queue!) -> Nat
    @since("3.13")
    shutdown!: (self: RefMut Queue!, immediate := Bool) => NoneType
```

| 注釈 | 意味 |
| ---- | ---- |
| `@since("3.N")` | 3.N から使える(3.N を含む) |
| `@until("3.N")` | 3.N まで使える(3.N を含む)。CPython の「removed in 3.13」は `@until("3.12")` |
| 両方 | 両方を満たす範囲 |

- 引数は `"メジャー.マイナー"` の文字列リテラルだけ。それ以外、同じ注釈の重複、空の範囲は宣言のエラー。
- 付けられるのは `.d.er` の `名前: 型`、`名前 = ...`、メソッドブロック内の宣言。
  `X <: Y` には付けない(`X` の宣言に付ける)。
- `.er` では使えない。

### 同じ名前の複数の宣言

シグネチャが変わった API は、範囲の重ならない宣言を並べる。

```python
@until("3.12")
.f: (x: Int) -> Int
@since("3.13")
.f: (x: Int, y := Int) -> Int
```

対象バージョンに合うものを残す。どれも合わなければ最後の宣言を残し、使用箇所で報告する。
範囲が重なっていれば、従来どおり再代入エラー。

### 診断

```text
AttributeWarning: `ShutDown` は Python 3.13 以降で使えます(対象は 3.12)
AttributeWarning: `makeSuite` は Python 3.12 までで使えます(対象は 3.13)
```

**警告**にする。正しく守られたコードをすべて見分けられるわけではないため(段階 3)。

## 実装

### 1. 構文 (erg_parser)

`@` の後に `Def` 以外が続くと構文エラーになる(parse.rs の `AtSign` の分岐)。
トップレベルでもメソッドブロック内でも同じ。

- `ast::TypeAscription` に `decorators: HashSet<Decorator>` を足す。`new` の引数は変えず、空で作る。
- `AtSign` の分岐で `Expr::TypeAscription` を受け付け、デコレータを入れる。
- `TypeAscription` を作り直す箇所で引き継ぐ。忘れると注釈が黙って消える。
  - desugar.rs: `Expr::Methods` の `ClassAttr::Decl` と、通常の `TypeAscription`
  - link_ast.rs: `flatten_method_decls`
- `.er` で型注釈にデコレータが付いていたら、lowering でエラーにする(現在は構文エラー)。

`名前 = ...` は変更不要。変数定義のデコレータは、すでに右辺を包む呼び出し
`since("3.13")(...)` として構文解析される。宣言側でこれを剥がす。

### 2. 範囲と対象バージョン (erg_common)

```rust
pub struct VersionRange { since: Option<(u8, u8)>, until: Option<(u8, u8)> }
```

- 比較は `(major, minor)` の組で行う。**`PythonVersion::le` は使わない**:
  先頭の条件が `major <= other.major` なので、3.13 ≤ 3.12 も真になる。
- 対象バージョンは `ErgConfig::target_version`、なければ `env_python_version()`。
  後者はプロセスを起動するので、`OnceLock` で一度だけにする。
  コード生成(`PyCodeGenerator::new`)も同じ関数を使い、検査と生成の対象を揃える。
- Python が見つからなければ検査しない。検査だけなら Python なしでも動くようにする。

### 3. 宣言 (erg_compiler/declare.rs)

`declare_module` の先頭、`pre_declare_chunk` より前に AST を一度走査する。

1. 注釈を読み、`名前 = ...` では包んでいる呼び出しを剥がす。
2. (レシーバ, 名前) ごとにまとめ、対象に合わない重複を除く。
3. 残った宣言の範囲を、登録時に `VarInfo` へ書く。

事前登録より前に選別するので、`declare_def` / `declare_instance` の再代入の判定はそのまま使える。

`VarInfo` に `availability: Option<VersionRange>` を足す。`VarInfo::new` の引数は変えず、
`None` で作る(呼び出しが 40 箇所以上ある)。登録は `assign_var_sig` を通るが、
`Context` 側の `VarInfo` と HIR 側の `VarInfo` は別に作られる。検査が見るのは前者。

### 4. 使用箇所の検査 (erg_compiler/lower.rs)

名前解決の後、`inc_ref` を呼んでいる次の 3 箇所で `check_availability(&vi, loc)` を呼ぶ。

| 箇所 | 例 |
| ---- | ---- |
| `lower_acc` の `Attr` | `q.ShutDown`、`{ShutDown;} = pyimport "queue"` |
| `lower_ident` | 注釈の付いた名前の直接参照 |
| `lower_call` の `attr_name` | `loader.makeSuite(C)`、`q.shutdown!()` |

- `.d.er` の中の参照(別名定義など)は検査しない。
- `x: q.ShutDown` のような型指定は別の経路(instantiate_spec.rs)を通る。段階 1 では対象外。

ELS は `warns` を診断として出すので、追加の対応は要らない見込み。

## 段階

| 段階 | 内容 |
| ---- | ---- |
| 1 | 上記 1〜4 と、既存のコメントの注釈への置き換え |
| 2 | `.pyi` の `sys.version_info` の条件を注釈に変換(erg_pydecl) |
| 3 | 利用側の分岐の理解。その後、警告をエラーに上げるか判断 |
| 4 | ELS の補完とホバーに範囲を表示 |

### 段階 1 で置き換える宣言

| ファイル | 現在のコメント | 注釈 |
| ---- | ---- | ---- |
| queue.d.er `.ShutDown` | `3.13+` | `@since("3.13")` |
| queue.d.er `Queue!.shutdown!` | なし | `@since("3.13")` |
| ssl.d.er `.rand_pseudo_bytes!` | `removed in Python 3.12` | `@until("3.11")` |
| unittest.d/loader.d.er の 3 関数 | `removed in Python 3.13` | `@until("3.12")` |
| asyncio.d/events.d.er `.AbstractEventLoopPolicy!` | `removed in Python 3.14` | `@until("3.13")` |
| dbm.d/`__init__`.d.er `.sqlite3` | sqlite3.d.er に `added in Python 3.13` | `@since("3.13")` |

`3.11+` や `added in Python 3.8` は、対応範囲(3.11〜)では常に真なので不要。
表の境界は 3.11〜3.15 の Python で `hasattr` / `find_spec` を使って確かめた。

### 段階 2

`pydecl` 機能の変換器だけが対象。機能なしの行単位の変換(`preprocess_pyi`)は変わらない。

- 条件は、3.0〜3.63 の各マイナーバージョンについて評価し、「真になりうる版」と「偽になりうる版」の
  2 つの集合にする。`if` 側は前者、`else` 側は後者の定義になる。
- 読めるのは `sys.version_info` 全体、`[:1]` / `[:2]`、`[0]` / `[1]`、`.major` / `.minor` と定数の比較と、
  その `and` / `or` / `not`。
- 読めない条件(`sys.platform` など)は、どの版でも両方ありうるとみなす。先に出た定義が採用され、
  従来と同じになる。`(3, 13, 1)` のような条件は、3.13 では両方ありうる。
- 名前ごとに宣言済みの版を記録し、後の定義は残りの版にだけ出す。範囲が重ならないので、
  宣言側の選別(上記 3)にそのまま渡せる。
- どの版でも成り立たない定義(`sys.version_info < (3,)`、つまり Python 2 用)は出さない。
- import や別名(`X = Y`)は宣言として出力しないが、名前は存在する。`if` 側が `from enum import StrEnum`、
  `else` 側が `class StrEnum` なら、`StrEnum` は import される版でも同じクラスとして宣言する。
- クラスを版ごとに定義し直している場合は、メンバーにも注釈を付ける。メソッドブロックは
  選ばれた 1 つのクラスにすべて付くので、注釈がないと別の版のメンバーが混ざる。
- 条件の中の型の別名(`X = int`)は版を区別せず、最後のものを使う(従来どおり)。

### 段階 3

型の絞り込みは使わない。対象バージョンは 1 つに決まっているので、条件を lowering した後に
「真・偽・不明」で評価し、実行されない式を lowering する間だけ警告を止める
(`unreachable_depth`)。

- 条件として読むのは `sys.version_info.major` / `.minor`(`[0]` / `[1]`)と整数リテラルの比較、
  `sys.version_info` とタプルの比較(`sys.version_info >= (3, 13)`)と、その `and` / `or` / `not`。`{version_info;} = pyimport "sys"` のような別名でもよい。
- 実行されない式になりうるのは、`if` / `if!` の両方の枝と、`and` / `or` の右辺(短絡評価される)。
- 型検査は実行されない枝でも行う。止めるのはバージョンの警告だけ。

次のものは理解しない。守られたコードにも警告が出る。

- 条件を変数に入れた場合(`new = sys.version_info.minor >= 13`)
- `assert` や、関数を途中で抜ける形
- `match sys.version_info.minor:`

`(3, 13, 1)` のようにマイクロ版まで指定した条件は、対象が 3.13 なら「不明」になる。
タプルの大小比較そのものは `docs/tuple-ordering-design.md` を参照。

これらが残っているので、警告はエラーに上げない。

### モジュール全体の注釈は見送る

typeshed の `VERSIONS` にあたる一覧は、今は作らない。コメントから分かる範囲では、対象は
`dbm.sqlite3` だけ。`dbm.sqlite3` 経由の利用は `.sqlite3` への注釈で拾えるが、
`pyimport "dbm/sqlite3"` と直接書いた場合は拾えない。対象が増えたら検討する。

## テスト

- 構文: トップレベルとメソッドブロックの宣言に付けられる。既存の `@Override` などは変わらない。
- 範囲: 境界(3.12 / 3.13)、両方の注釈、不正な引数、空の範囲。
- 使用箇所: 属性、分割代入、メソッド呼び出し、基底クラスのそれぞれで、
  対象が 3.12 なら警告が 1 件、3.13 なら 0 件。
- 重複した宣言: 対象によって選ばれる型が変わる。
- 対象は `target_version` を直接指定する。実行環境の Python に依存させない。

## 影響とリスク

- 注釈の付いた `.d.er` は、古い Erg では構文エラーになる。配布する宣言ファイルでは注意する。
- 警告は検査時の対象バージョンだけが基準。トランスパイルした `.py` を別のバージョンで
  実行する場合は保証しない。
- `VarInfo` を作り直す経路があると注釈が消える。使用箇所のテストを経路ごとに用意して防ぐ。
