use erg_common::error::{ErrorCore, ErrorKind::*, Location, SubMessage, did_you_mean};
use erg_common::io::Input;
use erg_common::python_util::{PythonVersion, VersionRange};
use erg_common::style::{StyledStr, StyledString, StyledStrings, Stylize};
use erg_common::traits::Locational;
use erg_common::{Str, switch_lang};

use crate::error::*;
use crate::hir::{Expr, Identifier};
use crate::ty::{HasType, Type, Visibility};
use crate::varinfo::VarInfo;

pub type LowerError = CompileError;
pub type LowerWarning = LowerError;
pub type LowerErrors = CompileErrors;
pub type LowerWarnings = LowerErrors;
pub type LowerResult<T> = CompileResult<T>;
pub type SingleLowerResult<T> = SingleCompileResult<T>;

/// What to write in Erg for a keyword of Python (or of another language) that Erg does
/// not have. Such a word is an ordinary, undefined name here, so without this the only
/// thing said about `def f(x):` is that `def` is not defined.
///
/// Every piece of code suggested here is checked by `tests/should_ok/foreign_keyword.er`.
pub fn foreign_keyword_hint(name: &str) -> Option<String> {
    let hint = match name {
        "def" | "fn" | "func" | "fun" | "function" => switch_lang!(
            "japanese" => format!("Ergに`{name}`はありません。関数は`f x = x + 1`のように定義します（副作用を持つプロシージャは`p! x = ...`）"),
            "simplified_chinese" => format!("Erg没有`{name}`。函数写作`f x = x + 1`（有副作用的过程写作`p! x = ...`）"),
            "traditional_chinese" => format!("Erg沒有`{name}`。函數寫作`f x = x + 1`（有副作用的過程寫作`p! x = ...`）"),
            "english" => format!("Erg has no `{name}`: define a function as `f x = x + 1` (a procedure, which may have side effects, as `p! x = ...`)"),
        ),
        "return" => switch_lang!(
            "japanese" => "Ergに`return`はありません。ブロックの最後の式がそのブロックの値になります",
            "simplified_chinese" => "Erg没有`return`。代码块最后一个表达式的值就是该代码块的值",
            "traditional_chinese" => "Erg沒有`return`。程式碼區塊最後一個表達式的值就是該區塊的值",
            "english" => "Erg has no `return`: the value of a block is its last expression",
        )
        .to_string(),
        "class" => switch_lang!(
            "japanese" => "Ergに`class`文はありません。クラスは`C = Class {x = Int}`のように定義します",
            "simplified_chinese" => "Erg没有`class`语句。类写作`C = Class {x = Int}`",
            "traditional_chinese" => "Erg沒有`class`陳述式。類別寫作`C = Class {x = Int}`",
            "english" => "Erg has no `class` statement: define a class as `C = Class {x = Int}`",
        )
        .to_string(),
        "lambda" => switch_lang!(
            "japanese" => "Ergに`lambda`はありません。無名関数は`x -> x + 1`のように書きます",
            "simplified_chinese" => "Erg没有`lambda`。匿名函数写作`x -> x + 1`",
            "traditional_chinese" => "Erg沒有`lambda`。匿名函數寫作`x -> x + 1`",
            "english" => "Erg has no `lambda`: write an anonymous function as `x -> x + 1`",
        )
        .to_string(),
        "while" => switch_lang!(
            "japanese" => "ループは`while! do! cond, do!:`と書き、本体を次の行から字下げして続けます",
            "simplified_chinese" => "循环写作`while! do! cond, do!:`，循环体从下一行开始缩进",
            "traditional_chinese" => "迴圈寫作`while! do! cond, do!:`，迴圈主體從下一行開始縮排",
            "english" => "write the loop as `while! do! cond, do!:` with its body indented on the next lines",
        )
        .to_string(),
        "for" => switch_lang!(
            "japanese" => "ループは`for! xs, x =>`と書き、本体を次の行から字下げして続けます",
            "simplified_chinese" => "循环写作`for! xs, x =>`，循环体从下一行开始缩进",
            "traditional_chinese" => "迴圈寫作`for! xs, x =>`，迴圈主體從下一行開始縮排",
            "english" => "write the loop as `for! xs, x =>` with its body indented on the next lines",
        )
        .to_string(),
        "else" | "elif" => switch_lang!(
            "japanese" => format!("Ergに`{name}`はありません。`if`は分岐を引数として受け取ります: `if cond, do a, do b`（場合分けが多いときは`match`）"),
            "simplified_chinese" => format!("Erg没有`{name}`。`if`把分支作为参数接收: `if cond, do a, do b`（分支较多时用`match`）"),
            "traditional_chinese" => format!("Erg沒有`{name}`。`if`把分支作為引數接收: `if cond, do a, do b`（分支較多時用`match`）"),
            "english" => format!("Erg has no `{name}`: `if` takes its branches as arguments, `if cond, do a, do b` (use `match` for several cases)"),
        ),
        "switch" | "case" => switch_lang!(
            "japanese" => format!("Ergに`{name}`はありません。`match x:`と書き、次の行から`パターン -> 値`を1行ずつ並べます"),
            "simplified_chinese" => format!("Erg没有`{name}`。写作`match x:`，然后每行写一个`模式 -> 值`"),
            "traditional_chinese" => format!("Erg沒有`{name}`。寫作`match x:`，然後每行寫一個`模式 -> 值`"),
            "english" => format!("Erg has no `{name}`: write `match x:` with one `pattern -> value` on each of the next lines"),
        ),
        "pass" => switch_lang!(
            "japanese" => "Ergに`pass`はありません。何もしない箇所には`None`と書きます",
            "simplified_chinese" => "Erg没有`pass`。什么都不做的地方写`None`",
            "traditional_chinese" => "Erg沒有`pass`。什麼都不做的地方寫`None`",
            "english" => "Erg has no `pass`: write `None` where nothing is to be done",
        )
        .to_string(),
        "break" | "continue" => switch_lang!(
            "japanese" => format!("Ergに`{name}`はありません。ループを続ける条件は`while! do! cond, ...`の`cond`に書き、残りの処理を飛ばすには`if!`で囲みます"),
            "simplified_chinese" => format!("Erg没有`{name}`。循环继续的条件写在`while! do! cond, ...`的`cond`中，要跳过其余部分就用`if!`包起来"),
            "traditional_chinese" => format!("Erg沒有`{name}`。迴圈繼續的條件寫在`while! do! cond, ...`的`cond`中，要跳過其餘部分就用`if!`包起來"),
            "english" => format!("Erg has no `{name}`: state when the loop goes on in the `cond` of `while! do! cond, ...`, and wrap what is to be skipped in an `if!`"),
        ),
        "try" | "except" | "finally" | "raise" | "throw" | "catch" => switch_lang!(
            "japanese" => format!("Ergに`{name}`はありません。エラーは値（`Result`）として返し、`?`で呼び出し元に伝えます。回復できない場合は`panic \"...\"`で停止します"),
            "simplified_chinese" => format!("Erg没有`{name}`。错误作为值（`Result`）返回，用`?`传给调用者；无法恢复时用`panic \"...\"`终止"),
            "traditional_chinese" => format!("Erg沒有`{name}`。錯誤作為值（`Result`）回傳，用`?`傳給呼叫者；無法恢復時用`panic \"...\"`終止"),
            "english" => format!("Erg has no `{name}`: an error is a value (a `Result`), handed on to the caller with `?`; `panic \"...\"` stops the program"),
        ),
        "let" | "var" | "val" | "const" | "auto" => switch_lang!(
            "japanese" => format!("Ergに`{name}`はありません。変数はキーワードなしで`x = 1`と定義します（後から変更するオブジェクトは`x = !1`）"),
            "simplified_chinese" => format!("Erg没有`{name}`。变量不用关键字，直接写`x = 1`（之后要修改的对象写`x = !1`）"),
            "traditional_chinese" => format!("Erg沒有`{name}`。變數不用關鍵字，直接寫`x = 1`（之後要修改的物件寫`x = !1`）"),
            "english" => format!("Erg has no `{name}`: a variable is defined without a keyword, `x = 1` (an object to be changed later, `x = !1`)"),
        ),
        "from" => switch_lang!(
            "japanese" => "モジュールの一部だけを取り込むには`{name;} = import \"module\"`と書きます（Pythonのモジュールは`pyimport`）",
            "simplified_chinese" => "只导入模块的一部分时写作`{name;} = import \"module\"`（Python模块用`pyimport`）",
            "traditional_chinese" => "只匯入模組的一部分時寫作`{name;} = import \"module\"`（Python模組用`pyimport`）",
            "english" => "to take some names out of a module write `{name;} = import \"module\"` (`pyimport` for a Python module)",
        )
        .to_string(),
        "null" | "nil" | "none" | "undefined" => did_you_mean("None"),
        // `'abc'` is a name that may contain any character, not a string
        _ if name.len() >= 2 && name.starts_with('\'') && name.ends_with('\'') => {
            let content = &name[1..name.len() - 1];
            switch_lang!(
                "japanese" => format!("`'...'`は文字列ではなく名前（識別子）です。文字列は`\"{content}\"`と書きます"),
                "simplified_chinese" => format!("`'...'`不是字符串，而是名称（标识符）。字符串写作`\"{content}\"`"),
                "traditional_chinese" => format!("`'...'`不是字串，而是名稱（識別字）。字串寫作`\"{content}\"`"),
                "english" => format!("`'...'` is a name (an identifier), not a string: write the string as `\"{content}\"`"),
            )
        }
        _ => return None,
    };
    Some(hint)
}

impl LowerError {
    pub fn syntax_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        desc: String,
        hint: Option<String>,
    ) -> Self {
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                desc,
                errno,
                SyntaxError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn unused_expr_warning(input: Input, errno: usize, expr: &Expr, caused_by: String) -> Self {
        let desc = switch_lang!(
            "japanese" => format!("式の評価結果(: {})が使われていません", expr.ref_t()),
            "simplified_chinese" => format!("表达式评估结果(: {})未使用", expr.ref_t()),
            "traditional_chinese" => format!("表達式評估結果(: {})未使用", expr.ref_t()),
            "english" => format!("the evaluation result of the expression (: {}) is not used", expr.ref_t()),
        );
        let discard = StyledString::new("discard", Some(HINT), Some(ATTR));
        let hint = switch_lang!(
            "japanese" => format!("値を使わない場合は、{discard}関数を使用してください"),
            "simplified_chinese" => format!("如果您不想使用该值，请使用{discard}函数"),
            "traditional_chinese" => format!("如果您不想使用該值，請使用{discard}函數"),
            "english" => format!("if you don't use the value, use {discard} function"),
        );
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(expr.loc(), vec![], Some(hint))],
                desc,
                errno,
                UnusedWarning,
                expr.loc(),
            ),
            input,
            caused_by,
        )
    }

    pub fn unused_subroutine_warning(
        input: Input,
        errno: usize,
        expr: &Expr,
        caused_by: String,
    ) -> Self {
        let desc = switch_lang!(
            "japanese" => format!("式の評価結果(: {})が使われていません", expr.ref_t()),
            "simplified_chinese" => format!("表达式评估结果(: {})未使用", expr.ref_t()),
            "traditional_chinese" => format!("表達式評估結果(: {})未使用", expr.ref_t()),
            "english" => format!("the evaluation result of the expression (: {}) is not used", expr.ref_t()),
        );
        let hint = switch_lang!(
            "japanese" => "呼び出しの()を忘れていませんか?".to_string(),
            "simplified_chinese" => "忘记了调用的()吗?".to_string(),
            "traditional_chinese" => "忘記了調用的()嗎?".to_string(),
            "english" => "perhaps you forgot the () in the call?".to_string(),
        );
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(expr.loc(), vec![], Some(hint))],
                desc,
                errno,
                UnusedWarning,
                expr.loc(),
            ),
            input,
            caused_by,
        )
    }

    pub fn duplicate_decl_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
    ) -> Self {
        let name = readable_name(name);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => format!("{name}は既に宣言されています"),
                    "simplified_chinese" => format!("{name}已声明"),
                    "traditional_chinese" => format!("{name}已聲明"),
                    "english" => format!("{name} is already declared"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn duplicate_definition_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
    ) -> Self {
        let name = readable_name(name);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => format!("{name}は既に定義されています"),
                    "simplified_chinese" => format!("{name}已定义"),
                    "traditional_chinese" => format!("{name}已定義"),
                    "english" => format!("{name} is already defined"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn violate_decl_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        spec_t: &Type,
        found_t: &Type,
    ) -> Self {
        let name = readable_name(name).with_color(WARN);
        let expect = format!("{spec_t}").with_color_and_attr(HINT, ATTR);
        let found = format!("{found_t}").with_color_and_attr(ERR, ATTR);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => format!("{name}は{expect}型として宣言されましたが、{found}型のオブジェクトが代入されています"),
                    "simplified_chinese" => format!("{name}被声明为{expect}，但分配了一个{found}对象"),
                    "traditional_chinese" => format!("{name}被聲明為{expect}，但分配了一個{found}對象"),
                    "english" => format!("{name} was declared as {expect}, but an {found} object is assigned"),
                ),
                errno,
                TypeError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn no_var_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        similar_name: Option<&str>,
    ) -> Self {
        let name = readable_name(name);
        let hint = foreign_keyword_hint(name).or_else(|| similar_name.map(did_you_mean));
        let found = name.with_color_and_attr(ERR, ATTR);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{found}という変数は定義されていません"),
                    "simplified_chinese" => format!("{found}未定义"),
                    "traditional_chinese" => format!("{found}未定義"),
                    "english" => format!("{found} is not defined"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn not_comptime_fn_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        similar_name: Option<&str>,
    ) -> Self {
        let name = readable_name(name);
        let hint = similar_name.map(did_you_mean);
        let found = name.with_color_and_attr(ERR, ATTR);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{found}はコンパイル時関数ではありません"),
                    "simplified_chinese" => format!("{found}不是编译时函数"),
                    "traditional_chinese" => format!("{found}不是編譯時函數"),
                    "english" => format!("{found} is not a compile-time function"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    /// TODO: replace `no_var_error` with this function
    pub fn detailed_no_var_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        similar_name: Option<&str>,
        _similar_info: Option<&VarInfo>,
    ) -> Self {
        let name = readable_name(name);
        let hint = foreign_keyword_hint(name).or_else(|| similar_name.map(did_you_mean));
        let found = name.with_color_and_attr(ERR, ATTR);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{found}という変数は定義されていません"),
                    "simplified_chinese" => format!("{found}未定义"),
                    "traditional_chinese" => format!("{found}未定義"),
                    "english" => format!("{found} is not defined"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn access_before_def_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        defined_line: u32,
        similar_name: Option<&str>,
    ) -> Self {
        let name = readable_name(name);
        // the most similar name of all is the one below, which is the name itself
        let hint = similar_name
            .filter(|similar| *similar != name)
            .map(did_you_mean)
            .unwrap_or_else(|| {
                switch_lang!(
                    "japanese" => format!("変数は定義した行より下でしか使えません。外側のスコープの{name}を使うつもりなら、{defined_line}行目で定義している方の名前を変えてください"),
                    "simplified_chinese" => format!("变量只能在定义它的那一行之后使用。如果想用的是外层作用域的{name}，请给第{defined_line}行定义的那个变量换个名称"),
                    "traditional_chinese" => format!("變數只能在定義它的那一行之後使用。如果想用的是外層作用域的{name}，請給第{defined_line}行定義的那個變數換個名稱"),
                    "english" => format!("a variable can be used only below the line that defines it. If the {name} of an outer scope is meant, give the one defined in line {defined_line} another name"),
                )
            });
        let hint = Some(hint);
        let found = name.with_color_and_attr(ERR, ATTR);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("定義({defined_line}行目)より前で{found}を参照することは出来ません"),
                    "simplified_chinese" => format!("在{found}定义({defined_line}行)之前引用是不允许的"),
                    "traditional_chinese" => format!("在{found}定義({defined_line}行)之前引用是不允許的"),
                    "english" => format!("cannot access {found} before its definition (line {defined_line})"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    /// Something is used while the module that defines it is being imported
    pub fn access_in_import_cycle_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
    ) -> Self {
        let name = readable_name(name);
        let hint = switch_lang!(
            "japanese" => format!("モジュールが互いにインポートし合っています。関数の中でなら、呼び出される時には定義済みなので{name}を参照できます。または、{name}の定義より下でこのモジュールをインポートしてください"),
            "simplified_chinese" => format!("模块之间相互导入。可以在函数中引用{name}，因为函数被调用时它已经定义。或者，在{name}的定义之后再导入本模块"),
            "traditional_chinese" => format!("模組之間相互導入。可以在函數中引用{name}，因為函數被呼叫時它已經定義。或者，在{name}的定義之後再導入本模組"),
            "english" => format!("the modules import each other. {name} can be used in a function, which is called when it is defined, or import this module below the definition of {name}"),
        );
        let found = name.with_color_and_attr(ERR, ATTR);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], Some(hint))],
                switch_lang!(
                    "japanese" => format!("{found}を定義するモジュールのインポートが終わる前に、{found}を参照することは出来ません"),
                    "simplified_chinese" => format!("在定义{found}的模块导入完成之前，不能引用{found}"),
                    "traditional_chinese" => format!("在定義{found}的模組導入完成之前，不能引用{found}"),
                    "english" => format!("cannot access {found} before the module that defines it is imported"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    /// `caller` is called while modules that import each other are loaded, and uses `name`,
    /// which is not defined yet. `is_own`: `name` is defined further down in this module.
    pub fn call_in_import_cycle_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        caller: &str,
        name: &str,
        is_own: bool,
    ) -> Self {
        let name = readable_name(name);
        let caller = readable_name(caller);
        let hint = if is_own {
            switch_lang!(
                "japanese" => format!("モジュールが互いにインポートし合っています。{name}の定義より下で{caller}を呼び出してください"),
                "simplified_chinese" => format!("模块之间相互导入。请在{name}的定义之后再调用{caller}"),
                "traditional_chinese" => format!("模組之間相互導入。請在{name}的定義之後再呼叫{caller}"),
                "english" => format!("the modules import each other. Call {caller} below the definition of {name}"),
            )
        } else {
            switch_lang!(
                "japanese" => format!("モジュールが互いにインポートし合っています。{caller}を関数の中で呼び出すか、{name}の定義より下でこのモジュールをインポートしてください"),
                "simplified_chinese" => format!("模块之间相互导入。请在函数中调用{caller}，或者在{name}的定义之后再导入本模块"),
                "traditional_chinese" => format!("模組之間相互導入。請在函數中呼叫{caller}，或者在{name}的定義之後再導入本模組"),
                "english" => format!("the modules import each other. Call {caller} in a function, or import this module below the definition of {name}"),
            )
        };
        let found = name.with_color_and_attr(ERR, ATTR);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], Some(hint))],
                switch_lang!(
                    "japanese" => format!("{caller}はまだ定義されていない{found}を使うため、ここで呼び出すことは出来ません"),
                    "simplified_chinese" => format!("{caller}使用了尚未定义的{found}，不能在此处调用"),
                    "traditional_chinese" => format!("{caller}使用了尚未定義的{found}，不能在此處呼叫"),
                    "english" => format!("cannot call {caller} here: it uses {found}, which is not defined yet"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn access_deleted_var_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        del_line: u32,
        similar_name: Option<&str>,
    ) -> Self {
        let name = readable_name(name);
        let hint = similar_name.map(did_you_mean);
        let found = name.with_color_and_attr(ERR, ATTR);
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("削除された変数{found}を参照することは出来ません({del_line}行目で削除)"),
                    "simplified_chinese" => format!("不能引用已删除的变量{found}({del_line}行)"),
                    "traditional_chinese" => format!("不能引用已刪除的變量{found}({del_line}行)"),
                    "english" => format!("cannot access deleted variable {found} (deleted at line {del_line})"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn no_type_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        similar_name: Option<&str>,
    ) -> Self {
        let name = readable_name(name);
        let hint = similar_name.map(did_you_mean);
        let found = StyledString::new(name, Some(ERR), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{found}という型は定義されていません"),
                    "simplified_chinese" => format!("{found}未定义"),
                    "traditional_chinese" => format!("{found}未定義"),
                    "english" => format!("Type {found} is not defined"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn not_a_type_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
    ) -> Self {
        let name = readable_name(name);
        let hint = {
            let n = StyledStr::new(name, Some(HINT), Some(ATTR));
            Some(switch_lang!(
                "japanese" => format!("{{{n}}}({n}のみを要素に持つ型)ではありませんか?"),
                "simplified_chinese" => format!("{{{n}}}({n}的元素只有{n})是不是?"),
                "traditional_chinese" => format!("{{{n}}}({n}的元素只有{n})是不是?"),
                "english" => format!("Do you mean {{{n}}}, a type that has only {n}?"),
            ))
        };
        let found = StyledString::new(name, Some(ERR), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{found}は型ではありません"),
                    "simplified_chinese" => format!("{found}不是类型"),
                    "traditional_chinese" => format!("{found}不是類型"),
                    "english" => format!("{found} is not a type"),
                ),
                errno,
                TypeError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    /// `x?` was applied to a value that can never be an error.
    pub fn invalid_try_operand_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        found: &Type,
    ) -> Self {
        let found = StyledString::new(found.to_string(), Some(ERR), Some(ATTR));
        let question = StyledStr::new("?", Some(HINT), Some(ATTR));
        let hint = Some(switch_lang!(
            "japanese" => format!("{question}演算子は`T or NoneType`や`T or E`(E <: BaseException)にのみ適用できます"),
            "simplified_chinese" => format!("{question}运算符只能应用于`T or NoneType`或`T or E`(E <: BaseException)"),
            "traditional_chinese" => format!("{question}運算符只能應用於`T or NoneType`或`T or E`(E <: BaseException)"),
            "english" => format!("the {question} operator is only applicable to `T or NoneType` or `T or E` (E <: BaseException)"),
        ));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{found}型の値はエラーになりえないため、{question}を適用できません"),
                    "simplified_chinese" => format!("{found}类型的值不可能是错误，因此无法应用{question}"),
                    "traditional_chinese" => format!("{found}類型的值不可能是錯誤，因此無法應用{question}"),
                    "english" => format!("a value of type {found} can never be an error, so {question} cannot be applied"),
                ),
                errno,
                TypeError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn sealed_trait_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
    ) -> Self {
        let name = readable_name(name);
        let found = StyledString::new(name, Some(ERR), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => format!("{found}は外部から実装できないトレイトです"),
                    "simplified_chinese" => format!("{found}是一个密封的特质，无法从外部实现"),
                    "traditional_chinese" => format!("{found}是一個密封的特質，無法從外部實現"),
                    "english" => format!("{found} is a sealed trait, so it cannot be implemented externally"),
                ),
                errno,
                TypeError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    /// `T = Subsume Int`: what a trait subsumes is a trait
    pub fn not_a_trait_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        typ: &Type,
    ) -> Self {
        let found = StyledString::new(readable_name(&typ.to_string()), Some(ERR), Some(ATTR));
        let hint = switch_lang!(
            "japanese" => "クラスを継承するには`Inherit`を使ってください",
            "simplified_chinese" => "要继承类，请使用`Inherit`",
            "traditional_chinese" => "要繼承類，請使用`Inherit`",
            "english" => "use `Inherit` to inherit a class",
        )
        .to_string();
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], Some(hint))],
                switch_lang!(
                    "japanese" => format!("{found}はトレイトではないので、`Subsume`できません"),
                    "simplified_chinese" => format!("{found}不是特质，无法`Subsume`"),
                    "traditional_chinese" => format!("{found}不是特質，無法`Subsume`"),
                    "english" => format!("{found} is not a trait, so it cannot be subsumed"),
                ),
                errno,
                TypeError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn type_not_found(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        typ: &Type,
    ) -> Self {
        let typ = StyledString::new(typ.to_string(), Some(ERR), Some(ATTR));
        let hint = Some(switch_lang!(
            "japanese" => format!("恐らくこれはErgコンパイラのバグです、{URL}へ報告してください"),
            "simplified_chinese" => format!("这可能是Erg编译器的错误，请报告给{URL}"),
            "traditional_chinese" => format!("這可能是Erg編譯器的錯誤，請報告給{URL}"),
            "english" => format!("This may be a bug of Erg compiler, please report to {URL}"),
        ));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{typ}という型が見つかりませんでした"),
                    "simplified_chinese" => format!("{typ}未定义"),
                    "traditional_chinese" => format!("{typ}未定義"),
                    "english" => format!("Type {typ} is not found"),
                ),
                errno,
                NameError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn no_attr_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        obj_t: &Type,
        name: &str,
        hint: Option<String>,
    ) -> Self {
        let found = StyledString::new(name, Some(ERR), Some(ATTR));
        let main_message = if obj_t.is_unbound_var() {
            switch_lang!(
                "japanese" => format!("型の分からないオブジェクトの属性{found}は参照できません"),
                "simplified_chinese" => format!("无法访问类型未知的对象的属性{found}"),
                "traditional_chinese" => format!("無法存取型別未知的物件的屬性{found}"),
                "english" => format!("cannot access attribute {found} of an object whose type is not known"),
            )
        } else {
            // `[1, 2, 3]` is a `List({1, 2, 3}, 3)`; its attributes are those of a `List(Nat, 3)`
            let obj_t = type_name(&attribute_owner(obj_t).derefine());
            switch_lang!(
                "japanese" => format!("{obj_t}型オブジェクトに{found}という属性はありません"),
                "simplified_chinese" => format!("{obj_t}对象没有属性{found}"),
                "traditional_chinese" => format!("{obj_t}對像沒有屬性{found}"),
                "english" => format!("{obj_t} object has no attribute {found}"),
            )
        };
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                main_message,
                errno,
                AttributeError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn singular_no_attr_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        obj_name: &str,
        obj_t: &Type,
        name: &str,
        similar_name: Option<&str>,
    ) -> Self {
        let hint = similar_name.map(did_you_mean);
        let found = StyledString::new(name, Some(ERR), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{obj_name}(: {obj_t})に{found}という属性はありません"),
                    "simplified_chinese" => format!("{obj_name}(: {obj_t})没有属性{found}"),
                    "traditional_chinese" => format!("{obj_name}(: {obj_t})沒有屬性{found}"),
                    "english" => format!("{obj_name}(: {obj_t}) has no attribute {found}"),
                ),
                errno,
                AttributeError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn shadow_special_namespace_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
    ) -> Self {
        let name = StyledStr::new(readable_name(name), Some(WARN), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => format!("特殊名前空間{name}と同名の変数は定義できません"),
                    "simplified_chinese" => format!("不能定义与特殊命名空间{name}同名的变量"),
                    "traditional_chinese" => format!("不能定義與特殊命名空間{name}同名的變量"),
                    "english" => format!("cannot define variable with the same name as special namespace {name}"),
                ),
                errno,
                AssignError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn reassign_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
    ) -> Self {
        let hint = switch_lang!(
            "japanese" => format!("変数の値は定義した後で変えられません。別の名前を使うか、後から変更するオブジェクトにしてください（`{name} = !0`と定義し、`{name}.update! n -> n + 1`で更新）"),
            "simplified_chinese" => format!("变量定义后其值不能改变。请使用另一个名称，或者使用可修改的对象（定义为`{name} = !0`，用`{name}.update! n -> n + 1`更新）"),
            "traditional_chinese" => format!("變數定義後其值不能改變。請使用另一個名稱，或者使用可修改的物件（定義為`{name} = !0`，用`{name}.update! n -> n + 1`更新）"),
            "english" => format!("the value of a variable does not change once it is defined. Use another name, or an object that can be changed later (define `{name} = !0`, update it with `{name}.update! n -> n + 1`)"),
        );
        let name = StyledStr::new(readable_name(name), Some(WARN), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], Some(hint))],
                switch_lang!(
                    "japanese" => format!("変数{name}に複数回代入することはできません"),
                    "simplified_chinese" => format!("不能为变量{name}分配多次"),
                    "traditional_chinese" => format!("不能為變量{name}分配多次"),
                    "english" => format!("variable {name} cannot be assigned more than once"),
                ),
                errno,
                AssignError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn del_error(
        input: Input,
        errno: usize,
        ident: &Identifier,
        is_const: bool,
        caused_by: String,
    ) -> Self {
        let prefix = if is_const {
            switch_lang!(
                "japanese" => "定数",
                "simplified_chinese" => "定数",
                "traditional_chinese" => "定數",
                "english" => "constant",
            )
        } else {
            switch_lang!(
                "japanese" => "組み込み変数",
                "simplified_chinese" => "内置变量",
                "traditional_chinese" => "内置變量",
                "english" => "built-in variable",
            )
        };
        let name = StyledString::new(readable_name(ident.inspect()), Some(WARN), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(ident.loc())],
                switch_lang!(
                    "japanese" => format!("{prefix}{name}は削除できません"),
                    "simplified_chinese" => format!("{prefix}{name}不能删除"),
                    "traditional_chinese" => format!("{prefix}{name}不能刪除"),
                    "english" => format!("{prefix} {name} cannot be deleted"),
                ),
                errno,
                NameError,
                ident.loc(),
            ),
            input,
            caused_by,
        )
    }

    pub fn visibility_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        vis: Visibility,
    ) -> Self {
        let hint = vis.is_private().then(|| {
            switch_lang!(
                "japanese" => format!("名前の前に`.`を付けて定義すると外から参照できます（`.{name}`）。定義したクラスの中からは`self::{name}`で参照できます"),
                "simplified_chinese" => format!("在名称前加`.`来定义（`.{name}`）即可从外部访问；在定义它的类内部用`self::{name}`访问"),
                "traditional_chinese" => format!("在名稱前加`.`來定義（`.{name}`）即可從外部存取；在定義它的類別內部用`self::{name}`存取"),
                "english" => format!("define it with a leading `.` (`.{name}`) to make it accessible from outside; inside the class that defines it, it is `self::{name}`"),
            )
        });
        let visibility = vis.modifier.display();
        let found = StyledString::new(readable_name(name), Some(ERR), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{found}は{visibility}変数です"),
                    "simplified_chinese" => format!("{found}是{visibility}变量",),
                    "traditional_chinese" => format!("{found}是{visibility}變量",),
                    "english" => format!("{found} is a {visibility} variable",),
                ),
                errno,
                VisibilityError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn override_error<S: Into<String>>(
        input: Input,
        errno: usize,
        name: &str,
        name_loc: Location,
        superclass: &Type,
        caused_by: S,
    ) -> Self {
        let name = StyledString::new(name, Some(ERR), Some(ATTR));
        let superclass = StyledString::new(format!("{superclass}"), Some(WARN), Some(ATTR));
        let hint = Some(
            switch_lang!(
                "japanese" => {
                    let mut ovr = StyledStrings::default();
                    ovr.push_str_with_color_and_attr("@Override", HINT, ATTR);
                    ovr.push_str("デコレータを使用してください");
                    ovr
            },
                "simplified_chinese" => {
                    let mut ovr = StyledStrings::default();
                    ovr.push_str("请使用");
                    ovr.push_str_with_color_and_attr("@Override", HINT, ATTR);
                    ovr.push_str("装饰器");
                    ovr
                },
                "traditional_chinese" => {
                    let mut ovr = StyledStrings::default();
                    ovr.push_str("請使用");
                    ovr.push_str_with_color_and_attr("@Override", HINT, ATTR);
                    ovr.push_str("裝飾器");
                    ovr
                },
                "english" => {
                    let mut ovr = StyledStrings::default();
                    ovr.push_str("use ");
                    ovr.push_str_with_color_and_attr("@Override", HINT, ATTR);
                    ovr.push_str(" decorator");
                    ovr
                },
            )
            .to_string(),
        );
        let sub_msg = switch_lang!(
            "japanese" => "デフォルトでオーバーライドはできません",
            "simplified_chinese" => "默认不可重写",
            "simplified_chinese" => "默認不可重寫",
            "english" => "cannot override by default",
        );
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(
                    name_loc,
                    vec![sub_msg.to_string()],
                    hint,
                )],
                switch_lang!(
                    "japanese" => format!(
                        "{name}は{superclass}で既に定義されています",
                    ),
                    "simplified_chinese" => format!(
                        "{name}已在{superclass}中定义",
                    ),
                    "traditional_chinese" => format!(
                        "{name}已在{superclass}中定義",
                    ),
                    "english" => format!(
                        "{name} is already defined in {superclass}",
                    ),
                ),
                errno,
                NameError,
                name_loc,
            ),
            input,
            caused_by.into(),
        )
    }

    pub fn inheritance_error(
        input: Input,
        errno: usize,
        class: String,
        loc: Location,
        caused_by: String,
        hint: Option<String>,
    ) -> Self {
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{class}は継承できません"),
                    "simplified_chinese" => format!("{class}不可继承"),
                    "traditional_chinese" => format!("{class}不可繼承"),
                    "english" => format!("{class} is not inheritable"),
                ),
                errno,
                InheritanceError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn file_error(
        input: Input,
        errno: usize,
        desc: String,
        loc: Location,
        caused_by: String,
        hint: Option<String>,
    ) -> Self {
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                desc,
                errno,
                IoError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn module_env_error(
        input: Input,
        errno: usize,
        mod_name: &str,
        loc: Location,
        caused_by: String,
    ) -> Self {
        let desc = switch_lang!(
            "japanese" => format!("{mod_name}モジュールはお使いの環境をサポートしていません"),
            "simplified_chinese" => format!("{mod_name}模块不支持您的环境"),
            "traditional_chinese" => format!("{mod_name}模塊不支持您的環境"),
            "english" => format!("module {mod_name} is not supported in your environment"),
        );
        Self::file_error(input, errno, desc, loc, caused_by, None)
    }

    pub fn import_error(
        input: Input,
        errno: usize,
        desc: String,
        loc: Location,
        caused_by: String,
        similar_erg_mod: Option<Str>,
        similar_py_mod: Option<Str>,
    ) -> Self {
        let mut erg_str = StyledStrings::default();
        let mut py_str = StyledStrings::default();
        let hint = switch_lang!(
        "japanese" => {
            match (similar_erg_mod, similar_py_mod) {
                (Some(erg), Some(py)) => {
                    erg_str.push_str("似た名前のergモジュールが存在します: ");
                    erg_str.push_str_with_color_and_attr(erg, HINT, ATTR);
                    py_str.push_str("似た名前のpythonモジュールが存在します: ");
                    py_str.push_str_with_color_and_attr(py, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("pythonのモジュールをインポートするためには");
                    hint.push_str_with_color_and_attr("pyimport", ACCENT, ATTR);
                    hint.push_str("を使用してください");
                    Some(hint.to_string())
                }
                (Some(erg), None) => {
                    erg_str.push_str("似た名前のergモジュールが存在します");
                    erg_str.push_str_with_color_and_attr(erg, ACCENT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("ergのモジュールをインポートするためには、pyimportではなく");
                    hint.push_str_with_color_and_attr("import", ACCENT, ATTR);
                    hint.push_str("を使用してください");
                    Some(hint.to_string())
                }
                (None, Some(py)) => {
                    py_str.push_str("似た名前のpythonモジュールが存在します");
                    py_str.push_str_with_color_and_attr(py, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("pythonのモジュールをインポートするためには、importではなく");
                    hint.push_str_with_color_and_attr("pyimport", ACCENT, ATTR);
                    hint.push_str("を使用してください");
                    Some(hint.to_string())
                }
                (None, None) => None,
            }
        },
        "simplified_chinese" => {
            match (similar_erg_mod, similar_py_mod) {
                (Some(erg), Some(py)) => {
                    erg_str.push_str("存在相似名称的erg模块: ");
                    erg_str.push_str_with_color_and_attr(erg, HINT, ATTR);
                    py_str.push_str("存在相似名称的python模块: ");
                    py_str.push_str_with_color_and_attr(py, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("要导入python模块,请使用");
                    hint.push_str_with_color_and_attr("pyimport", ACCENT, ATTR);
                    Some(hint.to_string())
                }
                (Some(erg), None) => {
                    erg_str.push_str("存在相似名称的erg模块: ");
                    erg_str.push_str_with_color_and_attr(erg, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("要导入erg模块,请使用");
                    hint.push_str_with_color_and_attr("import", ACCENT, ATTR);
                    hint.push_str("而不是pyimport");
                    Some(hint.to_string())
                }
                (None, Some(py)) => {
                    py_str.push_str("存在相似名称的python模块: ");
                    py_str.push_str_with_color_and_attr(py, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("要导入python模块,请使用");
                    hint.push_str_with_color_and_attr("pyimport", ACCENT, ATTR);
                    hint.push_str("而不是import");
                    Some(hint.to_string())
                }
                (None, None) => None,
            }
        },
        "traditional_chinese" => {
            match (similar_erg_mod, similar_py_mod) {
                (Some(erg), Some(py)) => {
                    erg_str.push_str("存在類似名稱的erg模塊: ");
                    erg_str.push_str_with_color_and_attr(erg, HINT, ATTR);
                    py_str.push_str("存在類似名稱的python模塊: ");
                    py_str.push_str_with_color_and_attr(py, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("要導入python模塊, 請使用");
                    hint.push_str_with_color_and_attr("pyimport", ACCENT, ATTR);
                    Some(hint.to_string())
                }
                (Some(erg), None) => {
                    erg_str.push_str("存在類似名稱的erg模塊: ");
                    erg_str.push_str_with_color_and_attr(erg, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("要導入erg模塊, 請使用");
                    hint.push_str_with_color_and_attr("import", ACCENT, ATTR);
                    hint.push_str("而不是pyimport");
                    Some(hint.to_string())
                }
                (None, Some(py)) => {
                    py_str.push_str("存在類似名稱的python模塊: ");
                    py_str.push_str_with_color_and_attr(py, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("要導入python模塊, 請使用");
                    hint.push_str_with_color_and_attr("pyimport", ACCENT, ATTR);
                    hint.push_str("而不是import");
                    Some(hint.to_string())
                }
                (None, None) => None,
            }
        },
        "english" => {
            match (similar_erg_mod, similar_py_mod) {
                (Some(erg), Some(py)) => {
                    erg_str.push_str("similar name erg module exists: ");
                    erg_str.push_str_with_color_and_attr(erg, HINT, ATTR);
                    py_str.push_str("similar name python module exists: ");
                    py_str.push_str_with_color_and_attr(py, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("to import python modules, use ");
                    hint.push_str_with_color_and_attr("pyimport", ACCENT, ATTR);
                    Some(hint.to_string())
                }
                (Some(erg), None) => {
                    erg_str.push_str("similar name erg module exists: ");
                    erg_str.push_str_with_color_and_attr(erg, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("to import erg modules, use ");
                    hint.push_str_with_color_and_attr("import", ACCENT, ATTR);
                    hint.push_str(" (not pyimport)");
                    Some(hint.to_string())
                }
                (None, Some(py)) => {
                    py_str.push_str("similar name python module exists: ");
                    py_str.push_str_with_color_and_attr(py, HINT, ATTR);
                    let mut hint  = StyledStrings::default();
                    hint.push_str("to import python modules, use ");
                    hint.push_str_with_color_and_attr("pyimport", ACCENT, ATTR);
                    hint.push_str(" (not import)");
                    Some(hint.to_string())
                }
                (None, None) => None,
            }
        },
        );
        // .to_string().is_empty() is not necessarily empty because there are Color or Attribute that are not displayed
        let msg = match (erg_str.is_empty(), py_str.is_empty()) {
            (false, false) => vec![erg_str.to_string(), py_str.to_string()],
            (false, true) => vec![erg_str.to_string()],
            (true, false) => vec![py_str.to_string()],
            (true, true) => vec![],
        };
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, msg, hint)],
                desc,
                errno,
                ImportError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn inner_typedef_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
    ) -> Self {
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => "型はトップレベルで定義されなければなりません".to_string(),
                    "simplified_chinese" => "类型必须在顶层定义".to_string(),
                    "traditional_chinese" => "類型必須在頂層定義".to_string(),
                    "english" => "types must be defined at the top level".to_string(),
                ),
                errno,
                TypeError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn declare_error(input: Input, errno: usize, loc: Location, caused_by: String) -> Self {
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => "d.erファイル内では宣言、別名定義のみが許可されています".to_string(),
                    "simplified_chinese" => "在d.er文件中只允许声明和别名定义".to_string(),
                    "traditional_chinese" => "在d.er文件中只允許聲明和別名定義".to_string(),
                    "english" => "declarations and alias definitions are only allowed in d.er files".to_string(),
                ),
                errno,
                SyntaxError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn invalid_type_cast_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        base: &Type,
        cast_to: &Type,
        hint: Option<String>,
    ) -> Self {
        let name = StyledString::new(name, Some(WARN), Some(ATTR));
        let base = StyledString::new(format!("{base}"), Some(WARN), Some(ATTR));
        let found = StyledString::new(format!("{cast_to}"), Some(ERR), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], hint)],
                switch_lang!(
                    "japanese" => format!("{name}: {base}を{found}にキャストすることはできません"),
                    "simplified_chinese" => format!("{name}: {base}无法转换为{found}"),
                    "traditional_chinese" => format!("{name}: {base}無法轉換為{found}"),
                    "english" => format!("{name}: {base} cannot be cast to {found}"),
                ),
                errno,
                TypeError,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn set_homogeneity_error(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
    ) -> Self {
        LowerError::syntax_error(
            input,
            errno,
            loc,
            caused_by,
            switch_lang!(
                "japanese" => "集合の要素は全て同じ型である必要があります",
                "simplified_chinese" => "集合元素必须全部是相同类型",
                "traditional_chinese" => "集合元素必須全部是相同類型",
                "english" => "all elements of a set must be of the same type",
            )
            .to_owned(),
            Some(
                switch_lang!(
                    "japanese" => "Int or Strなど明示的に型を指定してください",
                    "simplified_chinese" => "明确指定类型，例如: Int or Str",
                    "traditional_chinese" => "明確指定類型，例如: Int or Str",
                    "english" => "please specify the type explicitly, e.g. Int or Str",
                )
                .to_owned(),
            ),
        )
    }
}

impl LowerWarning {
    pub fn unused_warning(
        input: Input,
        errno: usize,
        loc: Location,
        name: &str,
        caused_by: String,
    ) -> Self {
        let name = StyledString::new(readable_name(name), Some(WARN), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => format!("{name}は使用されていません"),
                    "simplified_chinese" => format!("{name}未使用"),
                    "traditional_chinese" => format!("{name}未使用"),
                    "english" => format!("{name} is not used"),
                ),
                errno,
                UnusedWarning,
                loc,
            ),
            input,
            caused_by,
        )
    }

    /// `name` does not exist in `target`, the version of Python compiled for
    pub fn unavailable_warning(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
        range: VersionRange,
        target: PythonVersion,
    ) -> Self {
        let name = StyledString::new(readable_name(name), Some(WARN), Some(ATTR));
        let target = PythonVersion::new(target.major, target.minor, None);
        let too_old = range.since.filter(|&since| {
            target
                .minor
                .is_some_and(|minor| (target.major, minor) < since)
        });
        let msg = if let Some((major, minor)) = too_old {
            switch_lang!(
                "japanese" => format!("{name}はPython {major}.{minor}以降で使えます(対象は{target})"),
                "simplified_chinese" => format!("{name}从Python {major}.{minor}起可用(目标版本为{target})"),
                "traditional_chinese" => format!("{name}從Python {major}.{minor}起可用(目標版本為{target})"),
                "english" => format!("{name} is available since Python {major}.{minor} (the target is {target})"),
            )
        } else {
            let (major, minor) = range.until.unwrap_or_default();
            switch_lang!(
                "japanese" => format!("{name}はPython {major}.{minor}まで使えます(対象は{target})"),
                "simplified_chinese" => format!("{name}仅在Python {major}.{minor}及之前可用(目标版本为{target})"),
                "traditional_chinese" => format!("{name}僅在Python {major}.{minor}及之前可用(目標版本為{target})"),
                "english" => format!("{name} is available until Python {major}.{minor} (the target is {target})"),
            )
        };
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                msg,
                errno,
                AttributeWarning,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn union_return_type_warning(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        fn_name: &str,
        typ: &Type,
    ) -> Self {
        let fn_name = fn_name.with_color(Color::Yellow);
        let hint = switch_lang!(
            "japanese" => format!("`{fn_name}(...): {typ} = ...`など明示的に戻り値型を指定してください"),
            "simplified_chinese" => format!("请明确指定函数{fn_name}的返回类型，例如`{fn_name}(...): {typ} = ...`"),
            "traditional_chinese" => format!("請明確指定函數{fn_name}的返回類型，例如`{fn_name}(...): {typ} = ...`"),
            "english" => format!("please explicitly specify the return type of function {fn_name}, for example `{fn_name}(...): {typ} = ...`"),
        );
        LowerError::new(
            ErrorCore::new(
                vec![SubMessage::ambiguous_new(loc, vec![], Some(hint))],
                switch_lang!(
                    "japanese" => format!("関数{fn_name}の戻り値型が単一ではありません"),
                    "simplified_chinese" => format!("函数{fn_name}的返回类型不是单一的"),
                    "traditional_chinese" => format!("函數{fn_name}的返回類型不是單一的"),
                    "english" => format!("the return type of function {fn_name} is not single"),
                ),
                errno,
                TypeWarning,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn builtin_exists_warning(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
    ) -> Self {
        let name = StyledStr::new(readable_name(name), Some(WARN), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => format!("同名の組み込み関数{name}が既に存在します"),
                    "simplified_chinese" => format!("已存在同名的内置函数{name}"),
                    "traditional_chinese" => format!("已存在同名的內置函數{name}"),
                    "english" => format!("a built-in function named {name} already exists"),
                ),
                errno,
                NameWarning,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn use_cast_warning(input: Input, errno: usize, loc: Location, caused_by: String) -> Self {
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => "typing.castの使用は推奨されません、type narrowingなどを使ってください",
                    "simplified_chinese" => "不推荐使用typing.cast、请使用type narrowing等",
                    "traditional_chinese" => "不推薦使用typing.cast、請使用type narrowing等",
                    "english" => "using typing.cast is not recommended, please use type narrowing etc. instead",
                ),
                errno,
                TypeWarning,
                loc,
            ),
            input,
            caused_by,
        )
    }

    pub fn same_name_instance_attr_warning(
        input: Input,
        errno: usize,
        loc: Location,
        caused_by: String,
        name: &str,
    ) -> Self {
        let name = StyledStr::new(readable_name(name), Some(WARN), Some(ATTR));
        Self::new(
            ErrorCore::new(
                vec![SubMessage::only_loc(loc)],
                switch_lang!(
                    "japanese" => format!("同名のインスタンス属性{name}が存在します"),
                    "simplified_chinese" => format!("同名的实例属性{name}已存在"),
                    "traditional_chinese" => format!("同名的實例屬性{name}已存在"),
                    "english" => format!("an instance attribute named {name} already exists"),
                ),
                errno,
                NameWarning,
                loc,
            ),
            input,
            caused_by,
        )
    }
}
