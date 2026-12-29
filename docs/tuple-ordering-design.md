# タプルの大小比較 設計書

状態: 段階 1 は実装済み(`tuple_implements_ord`、`unify_ordered_tuples`。テストは `tests/should_ok/tuple_ord.er` と
`tests/should_err/tuple_ord.er`)。段階 2 も実装済み(`availability.rs` の `compare_version`、テストは
`tests/version_availability.rs` の `guarded`)。段階 3 は未着手。

## ゴール

```python
print!((1, 2) < (1, 3))                 # True
print!(max([(2, "a"), (1, "b")]))       # (2, "a")
if! sys.version_info >= (3, 13), do!:   # 型検査を通り、バージョンの警告も止まる
    print! "new"
```

現状はどれも型エラーになる。`sorted` と `.sort!` は要素に `Ord` を求めないので、タプルのリストでも今から使える。

実行時の変更は要らない。Erg のタプルは Python のタプルで、比較は Python に任せる。

## 仕様

比較できるのは、**先頭から順に組にした要素が、すべて比較できる**とき。`<` `<=` `>` `>=` で共通。

| 式 | 結果 | 理由 |
| -- | ---- | ---- |
| `(1, "a") < (2, "b")` | 可 | `Int` どうし、`Str` どうし |
| `(1, 2.5) < (1, 3)` | 可 | 数どうし |
| `((1, 2), 3) < ((1, 3), 0)` | 可 | 入れ子は再帰的に判定する |
| `(1, 2) < (1, 2, "a")` | 可 | 長さが違ってもよい。余った要素は比較されない |
| `sys.version_info >= (3, 13)` | 可 | 名前付きタプルは要素の並びとして扱う |
| `(1, 2) < (1, "a")` | エラー | 2 番目が `Int` と `Str` |
| `(1, None) < (1, None)` | エラー | `NoneType` に順序がない |
| `(1, 2) < 3` | エラー | 片方がタプルでない |

- 先頭の要素で結果が決まる `(1, 2) < (2, "a")` もエラーにする。Python では動くが、値に依存するため。
- `Ord` を実装するのは、すべての要素が `Ord` のタプル。`PartialOrd` も同様。
  これで `max` / `min` と `|T <: Ord|` の関数にもタプルを渡せる。
- 要素の型が `Int or Str` のときは比較できない。`Int` と `Str` がそれぞれ `Ord` でも、
  その 2 つは互いに比較できない。

## 実装

### 1. タプルが `Ord` / `PartialOrd` を実装する条件 (erg_compiler/context)

「要素がすべて実装していれば実装する」を 1 つの関数(`tuple_implements_ord`)に書き、次の 2 箇所から呼ぶ。

| 場所 | 役割 |
| ---- | ---- |
| `traits_supertype_of` (compare.rs) | 部分型の判定 |
| `trait_impl_exists` (generalize.rs) | 実装の有無の検査 |

片方だけでは通らない。部分型の判定だけを直した試作は、後の検査で「does not implement PartialOrd」になった。

要素の判定では、篩型を外した型が `Or` なら否とする。`(1, 2)` と `(1, "a")` を合わせた型は
2 番目が `{2, "a"}` になり、この条件がないと検査を通って実行時に `TypeError` になる(試作で確認)。

### 2. 比較演算子 (`get_binop_t`, inquire.rs)

両辺がタプルのときは、要素の組ごとに演算子の型 `|O <: PartialOrd|(O, O) -> Bool` を単一化する。

タプル全体を 1 つの `O` に合わせる今の方法では足りない。`version_info` は `NamedTuple`、`(3, 13)` は
`Tuple` なので、合わせると `GenericTuple` になり要素の型が失われる。`union` に `NamedTuple` の規則を
足す案もあるが、比較以外の式の型まで変わるので採らない。

- **判定ではなく単一化にする。** 判定だけだと、`f x, y = (x, 1) < (y, 2)` の `x` と `y` に制約が付かず、
  `f(1, "a")` が検査を通って実行時に落ちる(試作で確認)。
- **型変数を含む型に `derefine` を使わない。** 型変数が複製され、制約が元の変数に届かない。

この方式の試作では、型変数を含む例も、タプルを使わない `x < y` と同じ結果になった。

タプルとの大小比較では、`if x < (1, 3)` の中で `x` の型を絞り込まない(`cmp_guard_operand`, lower.rs)。
絞り込みは右辺の型 `(Nat, Nat)` を `x` に与えるので、`x` が `(1, 2.5)` なら `2.5` が `2` に変換されてしまう。

### 3. エラーメッセージ

1 と 2 だけだと「GenericTuple does not implement PartialOrd」と出て、原因が分からない。
何番目の要素が比較できないかを示す。

```
TypeError: the 2nd elements of the tuples cannot be compared: Nat and Str
```

`max` や `|T <: Ord|` の関数では、これまでどおり「cannot resolve overload」や「GenericTuple does not implement Ord」になる。

### 4. コンパイル時の評価 (`ValueObj`, ty/value.rs)

`X = (1, 2) < (1, 3)` は「cannot be evaluated at compile time」になる。`try_cmp` / `try_lt` などに
タプルを足し、最初に等しくない要素で決め、なければ長さで決める。
要素の比較が `None` なら全体も `None`(定数にしない)。`tests/const_diff.rs` で実行時の値と照合する。

### 5. バージョン条件 (`version_comparison`, availability.rs)

`sys.version_info` と整数リテラルのタプルの比較を条件として読む。左右が逆でもよい。
`version_info` は 5 要素あるので、短いタプルとは等しくならない。対象が 3.13 の場合:

| 条件 | 評価 | 理由 |
| ---- | ---- | ---- |
| `version_info >= (3, 13)` | 真 | |
| `version_info > (3, 13)` | 真 | 先頭が同じで `version_info` のほうが長い |
| `version_info <= (3, 13)` | 偽 | 同上 |
| `version_info == (3, 13)` | 偽 | 長さが違う |
| `version_info >= (3, 13, 1)` | 不明 | 実行時のマイクロ版は分からない |
| `version_info >= (3, 12, 1)` | 真 | マイナー版までで決まる |

不明のときは、今と同じく両方の枝で警告する。`.pyi` の変換(`erg_pydecl/src/version.rs`)と同じ規則。

## 段階

1. 型検査とエラーメッセージ(1〜3)
2. バージョン条件(5)。`docs/version-availability-design.md` の制限の記述も直す
3. コンパイル時の評価(4)

2 と 3 は互いに依存しない。

## テスト

- `tests/should_ok` / `tests/should_err`: 仕様の表の各行、型変数を含む関数、`max` / `min`、`|T <: Ord|`
- `tests/transpile_diff.rs`: 両方のバックエンドで同じ結果になること
- `tests/version_availability.rs`: 5 の表の各行(警告が出る例と出ない例)
- `tests/const_diff.rs`: 4

## 残る穴

最後のもの以外は、検査を通って実行時に `TypeError` になる。

- **長いタプルを短いタプルの型で受け取った場合。** Erg では `(Int, Int, Str)` が `(Int, Int)` の部分型なので、
  `f(x: (Int, Int), y: (Int, Int)) = x < y` に `(1, 2, "a")` と `(1, 2, 3)` を渡すと、見えない 3 番目で落ちる。
  塞ぐには部分型の規則を変えるか、引数どうしの比較を禁じることになるので、受け入れる。
- **`x: Ord, y: Ord` の比較。** `f(1, "a")` は今も検査を通る。タプルが `Ord` になるので、タプルでも起きる。
- **`max((1, 2), (1, "a"))`。** 1 つ目の引数を iterable、2 つ目を `default` とみなす多重定義が選ばれる。
  `max([1], 3)` も同じ理由で今から落ちる。Python の `default` はキーワード専用なので、`max` の型の問題として別に直す。

- **`(1, 2.5) < (1, "a")` でコンパイラが落ちる。** `2.5 < "a"` でスタックがあふれる既存の不具合による。別に直す。

## 対象外

- リストの大小比較(`[1, 2] < [1, 3]`)と `HomogenousTuple(T)`。どちらも今と同じく型エラー。
- 型を要素に持つタプルの比較(`(Int, 1) < (Nat, 1)`)。型エラーになる。
- `sys.version_info[:2]`。Erg では構文エラーになる。
