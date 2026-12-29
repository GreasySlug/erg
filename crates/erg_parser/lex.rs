//! defines and implements `Lexer` (Tokenizer).
use std::cmp::Ordering;

use erg_common::traits::{ExitStatus, New};
use unicode_xid::UnicodeXID;

use erg_common::cache::CacheSet;
use erg_common::config::ErgConfig;
use erg_common::io::Input;
use erg_common::traits::DequeStream;
use erg_common::traits::{Runnable, Stream};
use erg_common::{debug_power_assert, fn_name_full, normalize_newline, switch_lang};

use crate::error::{LexError, LexErrors, LexResult, LexerRunnerError, LexerRunnerErrors};
use crate::token::{Token, TokenCategory, TokenKind, TokenStream};
use TokenKind::*;

pub trait Lexable {
    fn lex(code: String) -> Result<TokenStream, (TokenStream, LexErrors)>;
}

pub struct SimpleLexer {}

impl Lexable for SimpleLexer {
    fn lex(code: String) -> Result<TokenStream, (TokenStream, LexErrors)> {
        Lexer::from_str(code).lex()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpFix {
    Prefix,
    Infix,
    Postfix,
}

impl OpFix {
    pub const fn is_prefix(&self) -> bool {
        matches!(self, Self::Prefix)
    }
    pub const fn is_infix(&self) -> bool {
        matches!(self, Self::Infix)
    }
}

/// Lexerは使い捨てなので、Runnerを用意
#[derive(Debug, Default)]
pub struct LexerRunner {
    cfg: ErgConfig,
}

impl New for LexerRunner {
    #[inline]
    fn new(cfg: ErgConfig) -> Self {
        Self { cfg }
    }
}

impl Runnable for LexerRunner {
    type Err = LexerRunnerError;
    type Errs = LexerRunnerErrors;
    const NAME: &'static str = "Erg lexer";

    #[inline]
    fn cfg(&self) -> &ErgConfig {
        &self.cfg
    }
    #[inline]
    fn cfg_mut(&mut self) -> &mut ErgConfig {
        &mut self.cfg
    }

    #[inline]
    fn finish(&mut self) {}

    #[inline]
    fn initialize(&mut self) {}

    #[inline]
    fn clear(&mut self) {}

    fn completeness_checker(&self) -> Option<erg_common::stdin::CompletenessChecker> {
        Some(Box::new(crate::parse::check_code_completeness))
    }

    fn exec(&mut self) -> Result<ExitStatus, Self::Errs> {
        let lexer = Lexer::from_str(self.cfg_mut().input.read());
        let ts = lexer
            .lex()
            .map_err(|(_, errs)| LexerRunnerErrors::convert(self.input(), errs))?;
        if cfg!(feature = "debug") {
            println!("{ts:?}");
        } else {
            println!("{ts}");
        }
        Ok(ExitStatus::OK)
    }

    fn eval(&mut self, src: String) -> Result<String, LexerRunnerErrors> {
        let lexer = Lexer::from_str(src);
        if cfg!(feature = "debug") {
            let ts = lexer
                .lex()
                .map_err(|(_, errs)| LexerRunnerErrors::convert(self.input(), errs))?;
            println!("{ts:?}");
            Ok(ts.to_string())
        } else {
            Ok(lexer
                .lex()
                .map_err(|(_, errs)| LexerRunnerErrors::convert(self.input(), errs))?
                .to_string())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    SingleLine,
    MultiLine(Quote),
    Not,
}

impl Interpolation {
    pub const fn is_in(&self) -> bool {
        matches!(self, Self::SingleLine | Self::MultiLine(_))
    }

    pub const fn quote(&self) -> Option<Quote> {
        match self {
            Self::MultiLine(q) => Some(*q),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quote {
    Single,
    Double,
}

impl Quote {
    pub const fn quotes(&self) -> &str {
        match self {
            Self::Single => "'''",
            Self::Double => "\"\"\"",
        }
    }

    pub const fn char(&self) -> char {
        match self {
            Self::Single => '\'',
            Self::Double => '"',
        }
    }

    pub const fn token_kind(&self) -> TokenKind {
        match self {
            Self::Single => TokenKind::DocComment,
            Self::Double => TokenKind::StrLit,
        }
    }
}

/// Lexes a source code and iterates tokens.
///
/// This can be used as an iterator or to generate a `TokenStream`.
///
/// NOTE: `Lexer` checks if indent/dedent is used in the correct format,
/// but cannot check if indent/dedent is used in the grammatically correct position; `Parser` does that.
#[derive(Debug)]
pub struct Lexer /*<'a>*/ {
    str_cache: CacheSet<str>,
    chars: Vec<char>,
    indent_stack: Vec<usize>,
    enclosure_level: usize,
    /// indicates the position in the entire source code
    cursor: usize,
    /// to determine the type of operators, etc.
    prev_token: Token,
    /// 0-origin, but Token.lineno will 1-origin
    lineno_token_starts: u32,
    /// 0-origin, indicates the column number in which the token appears
    col_token_starts: u32,
    /// What is open, innermost last: an interpolation, or (`Not`) a `{` inside of
    /// one, whose `}` is a brace and does not end the interpolation. The bottom is
    /// a `Not` and stays.
    interpol_stack: Vec<Interpolation>,
    /// Errors found in the middle of a token that goes on, e.g. an invalid escape in
    /// a string. Returned by the next calls of `next`.
    deferred_errs: Vec<LexError>,
    /// What `next_code_indent` found last: the indent, and up to where it holds.
    next_code_indent: Option<(usize, usize)>,
    /// Index into `chars` where the token currently being lexed starts.
    /// Set in `next` just before the first character is consumed, so string
    /// lexers can recover their verbatim source (see `raw_since_token_start`).
    token_start_cursor: usize,
    /// Whether comments are emitted as tokens rather than discarded.
    /// See [`Lexer::keep_comments`].
    keep_comments: bool,
}

impl Lexer /*<'a>*/ {
    pub fn new(mut input: Input) -> Self {
        let normed = normalize_newline(&input.read());
        Lexer {
            str_cache: CacheSet::new(),
            chars: normed.chars().collect::<Vec<char>>(),
            indent_stack: vec![],
            enclosure_level: 0,
            cursor: 0,
            prev_token: Token::new(TokenKind::BOF, "", 0, 0),
            lineno_token_starts: 0,
            col_token_starts: 0,
            interpol_stack: vec![Interpolation::Not],
            deferred_errs: vec![],
            next_code_indent: None,
            token_start_cursor: 0,
            keep_comments: false,
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(src: String) -> Self {
        let escaped = normalize_newline(&src);
        Lexer {
            str_cache: CacheSet::new(),
            chars: escaped.chars().collect::<Vec<char>>(),
            indent_stack: vec![],
            enclosure_level: 0,
            cursor: 0,
            prev_token: Token::new(TokenKind::BOF, "", 0, 0),
            lineno_token_starts: 0,
            col_token_starts: 0,
            interpol_stack: vec![Interpolation::Not],
            deferred_errs: vec![],
            next_code_indent: None,
            token_start_cursor: 0,
            keep_comments: false,
        }
    }

    /// Emit comments as [`TokenKind::Comment`] instead of discarding them.
    ///
    /// Off by default, and deliberately so: the parser, `SimpleParser` and
    /// ELS's semantic tokens all lex on the assumption that a comment never
    /// reaches them. Only tools that have to reproduce the source -- `erg fmt`
    /// -- should turn this on.
    ///
    /// ```text
    /// let ts = Lexer::from_str(src).keep_comments().lex()?;
    /// ```
    pub fn keep_comments(mut self) -> Self {
        self.keep_comments = true;
        self
    }

    pub fn lex(self) -> Result<TokenStream, (TokenStream, LexErrors)> {
        let mut result = TokenStream::empty();
        let mut errs = LexErrors::empty();
        for i in self {
            match i {
                Ok(token) => result.push(token),
                Err(err) => {
                    errs.push(err);
                }
            }
        }
        if errs.is_empty() {
            Ok(result)
        } else {
            Err((result, errs))
        }
    }

    fn emit_multiline_token(&mut self, kind: TokenKind, col_begin: u32, cont: &str) -> Token {
        let lines = cont.lines().count() as u32;
        self.emit_multiline_token_spanning(kind, col_begin, cont, lines, None)
    }

    /// Emits a multi-line token, taking its height from the verbatim source
    /// rather than from the decoded content, and recording that source on the
    /// token.
    ///
    /// The line number is back-computed as `current_line - height`, so a
    /// content that gained lines the source never had reports the token too
    /// early: `"""a\nb"""` decodes to two lines but occupies one. On the first
    /// line of a file that lands on 0, which `Locational` reads as
    /// `Location::Unknown` -- the literal loses its position entirely.
    fn emit_raw_multiline_token(
        &mut self,
        kind: TokenKind,
        col_begin: u32,
        cont: &str,
        raw: String,
    ) -> Token {
        let lines = raw.lines().count() as u32;
        self.emit_multiline_token_spanning(kind, col_begin, cont, lines, Some(raw))
    }

    fn emit_multiline_token_spanning(
        &mut self,
        kind: TokenKind,
        col_begin: u32,
        cont: &str,
        lines: u32,
        raw: Option<String>,
    ) -> Token {
        let cont = self.str_cache.get(cont);
        let lineno = (self.lineno_token_starts + 2).saturating_sub(lines);
        // cannot use String::len() for multi-byte characters
        let cont_len = cont.chars().count();
        let mut token = Token::new(kind, cont, lineno, col_begin);
        if let Some(raw) = raw {
            token = token.with_raw(raw);
        }
        self.prev_token = token.clone();
        self.col_token_starts += cont_len as u32;
        token
    }

    /// The verbatim source of the token being lexed, from `token_start_cursor`
    /// up to the cursor.
    ///
    /// String lexers decode escapes into the token's `content` (`\n` becomes a
    /// real newline, `\t` becomes four spaces), so `content` cannot reproduce
    /// the source. Slicing `chars` avoids having to rebuild the original text
    /// branch by branch, and is correct by construction.
    ///
    /// Note this is the source *after* `normalize_newline`, so CRLF input comes
    /// back as LF — which is what a formatter wants to emit anyway.
    fn raw_since_token_start(&self) -> String {
        self.source_slice(self.token_start_cursor)
    }

    /// The source text between `start` and the cursor.
    fn source_slice(&self, start: usize) -> String {
        self.chars[start..self.cursor].iter().collect()
    }

    /// Emits a comment token covering `start..cursor`, or `None` when comments
    /// are being discarded.
    ///
    /// `prev_token` is deliberately restored afterwards. `op_fix_of` decides
    /// whether `+`/`-`/`*`/`**` are prefix or infix from `prev_token`'s
    /// category, so a comment has to stay as invisible to the lexer as it was
    /// when it was thrown away -- otherwise adding one would silently change
    /// how the code that follows it parses.
    fn emit_comment(&mut self, start: usize, col_begin: u32) -> Option<Token> {
        if !self.keep_comments {
            return None;
        }
        let cont = self.source_slice(start);
        let lines = cont.lines().count() as u32;
        let prev = self.prev_token.clone();
        let token = self.emit_multiline_token_spanning(Comment, col_begin, &cont, lines, None);
        self.prev_token = prev;
        Some(token)
    }

    fn emit_singleline_token(&mut self, kind: TokenKind, cont: &str) -> Token {
        let cont = self.str_cache.get(cont);
        let lineno = self.lineno_token_starts + 1;
        // cannot use String::len() for multi-byte characters
        let cont_len = cont.chars().count();
        let token = Token::new(kind, cont, lineno, self.col_token_starts);
        self.prev_token = token.clone();
        self.col_token_starts += cont_len as u32;
        token
    }

    #[inline]
    fn accept(&mut self, kind: TokenKind, cont: &str) -> Option<LexResult<Token>> {
        Some(Ok(self.emit_singleline_token(kind, cont)))
    }

    fn deny_feature(&mut self, cont: &str, feat_name: &str) -> Option<LexResult<Token>> {
        let token = self.emit_singleline_token(Illegal, cont);
        Some(Err(LexError::feature_error(0, token.loc(), feat_name)))
    }

    pub fn is_valid_start_symbol_ch(c: char) -> bool {
        c == '_' || c == '\'' || UnicodeXID::is_xid_start(c)
    }

    pub fn is_valid_continue_symbol_ch(c: char) -> bool {
        UnicodeXID::is_xid_continue(c) && !('０'..='９').contains(&c)
    }

    /// Detect `c` is a bidirectional overriding character.
    /// [CVE-2021-42574: homoglyph attack](https://blog.rust-lang.org/2021/11/01/cve-2021-42574.html) countermeasures.
    pub fn is_bidi(c: char) -> bool {
        matches!(c, '\u{200F}' | '\u{202B}' | '\u{202E}' | '\u{2067}')
    }

    #[inline]
    fn is_definable_operator(s: &str) -> bool {
        matches!(
            s,
            "+_" | "_+_"
                | "-_"
                | "_-_"
                | "*"
                | "/"
                | "//"
                | "**"
                | "%"
                | "~"
                | "&&"
                | "||"
                | "^"
                | ">>"
                | "<<"
                | "=="
                | "!="
                | ">"
                | "<"
                | ">="
                | "<="
                | "dot"
                | "cross"
        )
    }

    // +, -, * etc. may be pre/bin
    // and, or, is!, isnot!, in, notin, as, dot, cross may be bin/function
    fn op_fix(&self) -> Option<OpFix> {
        self.op_fix_of(1)
    }

    /// `op_len`: the length of the (already consumed) operator, e.g. 1 for `*`, 2 for `**`
    fn op_fix_of(&self, op_len: usize) -> Option<OpFix> {
        match self.prev_token.category() {
            // unary: `[ +`, `= +`, `+ +`, `, +`, `:: +`
            TokenCategory::LEnclosure
            | TokenCategory::BinOp
            | TokenCategory::UnaryOp
            | TokenCategory::Separator
            | TokenCategory::SpecialBinOp
            | TokenCategory::DefOp
            | TokenCategory::LambdaOp
            | TokenCategory::StrInterpLeft
            | TokenCategory::StrInterpMid
            | TokenCategory::BOF => Some(OpFix::Prefix),
            TokenCategory::REnclosure
            | TokenCategory::Literal
            | TokenCategory::StrInterpRight
            // a postfix operator ends an operand, so what follows is infix: `x? + 1`
            | TokenCategory::PostfixOp
            | TokenCategory::Symbol => {
                let before_op = self
                    .cursor
                    .checked_sub(op_len + 1)
                    .and_then(|i| self.chars.get(i).copied());
                match (before_op, self.peek_cur_ch()) {
                    (Some(' '), Some(' ')) => Some(OpFix::Infix), // x + 1: bin
                    (Some(' '), Some(_)) => Some(OpFix::Prefix),  // x +1: unary
                    (Some(_), Some(' ')) => Some(OpFix::Infix),   // x+ 1 : bin
                    (Some(_), Some(_)) => Some(OpFix::Infix),     // x+1: bin
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn prev_can_be_receiver(&self) -> bool {
        self.prev_token.category_is(TokenCategory::Symbol)
            || self.prev_token.category_is(TokenCategory::REnclosure)
            || self.prev_token.category_is(TokenCategory::StrInterpRight)
            || self.prev_token.category_is(TokenCategory::PostfixOp)
    }

    fn is_zero(s: &str) -> bool {
        s.replace("-0", "").replace('0', "").is_empty()
    }

    /// emit_tokenで一気にcol_token_startsを移動させるのでここでは移動させない
    fn consume(&mut self) -> Option<char> {
        let now = self.cursor;
        self.cursor += 1;
        self.chars.get(now).copied()
    }

    fn peek_prev_ch(&self) -> Option<char> {
        self.chars.get(self.cursor.checked_sub(1)?).copied()
    }

    #[inline]
    fn peek_cur_ch(&self) -> Option<char> {
        self.chars.get(self.cursor).copied()
    }

    #[inline]
    fn peek_next_ch(&self) -> Option<char> {
        self.chars.get(self.cursor + 1).copied()
    }

    /// The operator of an augmented assignment (`+` of `+=`) if one starts at the cursor.
    ///
    /// Caught here and not in the parser because there it is not one construct: `a += 1`
    /// is read as a call of `a` with a signed argument, `a *= 1` as a multiplication.
    fn augmented_assign_op(&self) -> Option<&'static str> {
        const OPS: [&str; 10] = ["**", "//", "<<", ">>", "+", "-", "*", "/", "%", "@"];
        let rest = self.chars.get(self.cursor..)?;
        OPS.into_iter().find(|op| {
            let len = op.len();
            rest.len() > len
                && op.chars().zip(rest).all(|(l, r)| l == *r)
                && rest[len] == '='
                // not `==` or `=>` after an operator, whatever that would be
                && !matches!(rest.get(len + 1), Some('=' | '>'))
        })
    }

    fn lex_comment(&mut self) -> LexResult<Option<Token>> {
        // debug_power_assert!(self.consume(), ==, Some('#'));
        let start = self.cursor;
        let col_begin = self.col_token_starts;
        let mut s = "".to_string();
        while self.peek_cur_ch().map(|cur| cur != '\n').unwrap_or(false) {
            if Self::is_bidi(self.peek_cur_ch().unwrap()) {
                let comment = self.emit_singleline_token(Illegal, &s);
                return Err(LexError::syntax_error(
                    line!() as usize,
                    comment.loc(),
                    switch_lang!(
                        "japanese" => "不正なユニコード文字(双方向オーバーライド)がコメント中に使用されています",
                        "simplified_chinese" => "注释中使用了非法的unicode字符（双向覆盖）",
                        "traditional_chinese" => "註釋中使用了非法的unicode字符（雙向覆蓋）",
                        "english" => "invalid unicode character (bi-directional override) in comments",
                    ),
                    None,
                ));
            }
            s.push(self.consume().unwrap());
        }
        Ok(self.emit_comment(start, col_begin))
    }

    fn lex_multi_line_comment(&mut self) -> LexResult<Option<Token>> {
        let start = self.cursor;
        let col_begin = self.col_token_starts;
        let mut s = "".to_string();
        let mut nest_level = 0;
        while let Some(c) = self.peek_cur_ch() {
            if let Some(next_c) = self.peek_next_ch() {
                match (c, next_c) {
                    ('#', '[') => nest_level += 1,
                    (']', '#') => {
                        nest_level -= 1;
                        if nest_level == 0 {
                            self.consume(); // ]
                            self.consume(); // #
                            return Ok(self.emit_comment(start, col_begin));
                        }
                    }
                    _ => {}
                }
                if c == '\n' {
                    self.lineno_token_starts += 1;
                    self.col_token_starts = 0;
                    s.clear();
                    self.consume();
                    continue;
                }
            }
            if Self::is_bidi(c) {
                let comment = self.emit_singleline_token(Illegal, &s);
                return Err(LexError::syntax_error(
                    line!() as usize,
                    comment.loc(),
                    switch_lang!(
                        "japanese" => "不正なユニコード文字(双方向オーバーライド)がコメント中に使用されています",
                        "simplified_chinese" => "注释中使用了非法的unicode字符（双向覆盖）",
                        "traditional_chinese" => "註釋中使用了非法的unicode字符（雙向覆蓋）",
                        "english" => "invalid unicode character (bi-directional override) in comments",
                    ),
                    None,
                ));
            }
            s.push(self.consume().unwrap());
        }
        let comment = self.emit_singleline_token(Illegal, &s);
        let hint = switch_lang!(
            "japanese" => format!("`]#`の数があと{nest_level}個必要です"),
            "simplified_chinese" => format!("需要{nest_level}个`]#`"),
            "traditional_chinese" => format!("需要{nest_level}個`]#`"),
            "english" => format!("{nest_level} `]#`(s) are needed"),
        );
        Err(LexError::incomplete_input_error(
            line!() as usize,
            comment.loc(),
            switch_lang!(
            "japanese" => "複数行コメントが]#で閉じられていません",
            "simplified_chinese" => "未用]#号结束的多处评论",
            "traditional_chinese" => "多條評論未用]#關閉",
            "english" => "multi-comment is not closed with ]#",
            ),
            Some(hint),
        ))
    }

    /// If the line that starts at `start` holds nothing but spaces and comments: the
    /// number of its leading spaces, where it ends (at its `\n`, or at the end of the
    /// input), and whether it has a comment.
    ///
    /// Such a line says nothing about the block structure, however it is indented:
    /// a comment at column 0 does not end a function body. A `#[ ... ]#` counts if
    /// only spaces follow it on the line it is closed on.
    fn blank_line(&self, start: usize) -> Option<(usize, usize, bool)> {
        let mut i = start;
        while self.chars.get(i) == Some(&' ') {
            i += 1;
        }
        let spaces = i - start;
        let mut has_comment = false;
        loop {
            match self.chars.get(i) {
                None | Some('\n') => return Some((spaces, i, has_comment)),
                Some('#') if self.chars.get(i + 1) == Some(&'[') => {
                    has_comment = true;
                    // as `lex_multi_line_comment` reads it
                    let mut nest_level = 0;
                    loop {
                        match (self.chars.get(i), self.chars.get(i + 1)) {
                            (Some('#'), Some('[')) => nest_level += 1,
                            (Some(']'), Some('#')) => {
                                nest_level -= 1;
                                if nest_level == 0 {
                                    i += 2;
                                    break;
                                }
                            }
                            // not closed: an error, whatever the indent is
                            (None, _) | (_, None) => {
                                return Some((spaces, self.chars.len(), true));
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                    while self.chars.get(i) == Some(&' ') {
                        i += 1;
                    }
                }
                Some('#') => {
                    while self.chars.get(i).is_some_and(|c| *c != '\n') {
                        i += 1;
                    }
                    return Some((spaces, i, true));
                }
                Some(_) => return None,
            }
        }
    }

    /// The indent of the first line from the cursor on that has code, 0 if there is none.
    fn next_code_indent(&mut self) -> usize {
        match self.next_code_indent {
            Some((until, indent)) if self.cursor < until => return indent,
            _ => {}
        }
        let mut start = self.cursor;
        let indent = loop {
            match self.blank_line(start) {
                Some((_, end, _)) if end >= self.chars.len() => break 0,
                Some((_, end, _)) => start = end + 1,
                None => {
                    break self.chars[start..]
                        .iter()
                        .take_while(|c| **c == ' ')
                        .count();
                }
            }
        };
        // `start` is where the line with code starts, or the last line
        self.next_code_indent = Some((start.max(self.cursor + 1), indent));
        indent
    }

    /// The cursor is at the start of a line of only a comment, which has `spaces`
    /// before it. The comment takes no part in the block structure, but is given a
    /// place in it, for those who keep comments (`erg fmt`): in the block the next line
    /// of code is in, or opens, unless it is indented as an enclosing block that this
    /// line closes.
    ///
    /// ```erg
    /// f x =
    ///         # in the block of `f`, which it does not open
    ///     y = x
    /// # in the block of `f`: it goes on
    ///     y
    ///     # in the block of `f`
    /// # out of it
    /// z = 1
    /// ```
    fn lex_comment_line_indent(&mut self, spaces: usize) -> Option<LexResult<Token>> {
        let depth = self.indent_stack.iter().sum::<usize>();
        let next = self.next_code_indent();
        let target = if next > depth {
            if spaces > depth { next } else { depth }
        } else {
            // the innermost of the blocks that are still open at this indent
            let at_least = spaces.clamp(next, depth);
            let mut level = 0;
            let mut found = depth;
            for indent in self.indent_stack.iter() {
                if level >= at_least {
                    found = level;
                    break;
                }
                level += indent;
            }
            found
        };
        match target.cmp(&depth) {
            Ordering::Greater => {
                self.col_token_starts += depth as u32;
                let indent = self.emit_singleline_token(Indent, &" ".repeat(target - depth));
                self.indent_stack.push(target - depth);
                self.cursor += spaces;
                self.col_token_starts = spaces as u32;
                Some(Ok(indent))
            }
            Ordering::Less => {
                // one block at a time: the next call finds the line again
                self.indent_stack.pop();
                Some(Ok(self.emit_singleline_token(Dedent, "")))
            }
            Ordering::Equal => {
                self.cursor += spaces;
                self.col_token_starts += spaces as u32;
                None
            }
        }
    }

    fn lex_space_indent_dedent(&mut self) -> Option<LexResult<Token>> {
        let is_line_start = self.cursor == 0 || self.peek_prev_ch() == Some('\n');
        if is_line_start && self.enclosure_level == 0 {
            match self.blank_line(self.cursor) {
                Some((spaces, _, true)) => return self.lex_comment_line_indent(spaces),
                Some((spaces, _, false)) => {
                    self.cursor += spaces;
                    self.col_token_starts += spaces as u32;
                    if self.peek_cur_ch() == Some('\n') {
                        self.consume();
                        let token = self.emit_singleline_token(Newline, "\n");
                        self.lineno_token_starts += 1;
                        self.col_token_starts = 0;
                        return Some(Ok(token));
                    }
                    // the end of the input
                    return None;
                }
                None => {}
            }
        }
        let is_line_break_after =
            self.cursor > 0 && !self.indent_stack.is_empty() && self.peek_prev_ch() == Some('\n');
        let is_space = self.peek_cur_ch() == Some(' ');
        let is_linebreak = self.peek_cur_ch() == Some('\n');
        let is_empty = is_space || is_linebreak;
        let is_toplevel = is_line_break_after && !is_empty;
        if is_toplevel && self.enclosure_level == 0 {
            let dedent = self.emit_singleline_token(Dedent, "");
            self.indent_stack.pop();
            self.col_token_starts = 0;
            return Some(Ok(dedent));
        } else if is_linebreak && self.enclosure_level == 0 {
            self.consume();
            let token = self.emit_singleline_token(Newline, "\n");
            self.lineno_token_starts += 1;
            self.col_token_starts = 0;
            return Some(Ok(token));
        }
        let mut spaces = "".to_string();
        while let Some(' ') = self.peek_cur_ch() {
            spaces.push(self.consume().unwrap());
        }
        // indent in the first line: error
        if !spaces.is_empty() && self.prev_token.is(BOF) {
            let space = self.emit_singleline_token(Illegal, &spaces);
            Some(Err(LexError::syntax_error(
                line!() as usize,
                space.loc(),
                switch_lang!(
                    "japanese" => "インデントが不正です",
                    "simplified_chinese" => "无效缩进",
                    "traditional_chinese" => "無效縮進",
                    "english" => "invalid indent",
                ),
                None,
            )))
        } else if is_line_start && (self.prev_token.is(Newline) || self.prev_token.is(Dedent)) {
            self.lex_indent_dedent(spaces)
        } else {
            self.col_token_starts += spaces.len() as u32;
            None
        }
    }

    /// The semantic correctness of the use of indent/dedent will be analyzed with `Parser`
    fn lex_indent_dedent(&mut self, spaces: String) -> Option<LexResult<Token>> {
        let spaces_len = spaces.len();
        // same as the CPython's limit
        if spaces_len > 100 {
            let token = self.emit_singleline_token(Indent, &spaces);
            return Some(Err(LexError::syntax_error(
                line!() as usize,
                token.loc(),
                switch_lang!(
                    "japanese" => "インデントが深すぎます",
                    "simplified_chinese" => "缩进太深",
                    "traditional_chinese" => "縮進太深",
                    "english" => "indentation is too deep",
                ),
                Some(
                    switch_lang!(
                        "japanese" => "コードが複雑すぎます。処理を分割してください",
                        "simplified_chinese" => "代码过于复杂，请拆分过程",
                        "traditional_chinese" => "代碼過於復雜，請拆分過程",
                        "english" => "The code is too complicated. Please split the process",
                    )
                    .into(),
                ),
            )));
        }
        let mut is_valid_dedent = false;
        let calc_indent_and_validate = |sum: usize, x: &usize| {
            if sum + *x == spaces_len || spaces_len == 0 {
                is_valid_dedent = true;
            }
            sum + *x
        };
        let sum_indent = self.indent_stack.iter().fold(0, calc_indent_and_validate);
        match sum_indent.cmp(&spaces_len) {
            Ordering::Less => {
                let indent_len = spaces_len.saturating_sub(sum_indent);
                self.col_token_starts += sum_indent as u32;
                let indent = self.emit_singleline_token(Indent, &" ".repeat(indent_len));
                self.indent_stack.push(indent_len);
                Some(Ok(indent))
            }
            Ordering::Greater => {
                self.cursor -= spaces_len;
                self.indent_stack.pop();
                if is_valid_dedent {
                    let dedent = self.emit_singleline_token(Dedent, "");
                    Some(Ok(dedent))
                } else {
                    let invalid_dedent = self.emit_singleline_token(Dedent, "");
                    let hint = if self.peek_cur_ch() == Some('\n') {
                        Some("unnecessary spaces after linebreak".into())
                    } else { None };
                    Some(Err(LexError::syntax_error(
                        line!() as usize,
                        invalid_dedent.loc(),
                        switch_lang!(
                            "japanese" => "インデントが不正です",
                            "simplified_chinese" => "无效缩进",
                            "traditional_chinese" => "無效縮進",
                            "english" => "invalid indent",
                        ),
                        hint.or_else(|| Some(switch_lang!(
                            "japanese" => "この行の字下げは、外側のどのブロックとも揃っていません。上の行のいずれかと同じ深さにしてください",
                            "simplified_chinese" => "这一行的缩进与外层任何代码块都不对齐。请与上面某一行的缩进保持一致",
                            "traditional_chinese" => "這一行的縮排與外層任何區塊都不對齊。請與上面某一行的縮排保持一致",
                            "english" => "the indent of this line matches none of the enclosing blocks: align it with one of the lines above",
                        ).to_string())),
                    )))
                }
            }
            Ordering::Equal /* if indent_sum == space.len() */ => {
                self.col_token_starts += spaces_len as u32;
                None
            }
        }
    }

    /// Whether `c`, followed by `next`, starts an exponent and not a symbol.
    /// A bare `e` does not: `3e` is `3 * e`, the same way `3x` is `3 * x`.
    fn is_exponent_start(c: char, next: Option<char>) -> bool {
        (c == 'e' || c == 'E') && next.is_some_and(|n| n == '+' || n == '-' || n.is_ascii_digit())
    }

    /// The `e5` of `245e5`: an optional sign and then at least one digit.
    fn lex_exponent(&mut self, mantissa: String) -> LexResult<Token> {
        let mut num = mantissa;
        debug_power_assert!(self.peek_cur_ch().map(|c| c == 'e' || c == 'E'), ==, Some(true));
        num.push(self.consume().unwrap()); // e | E
        if self.peek_cur_ch().is_some_and(|c| c == '+' || c == '-') {
            num.push(self.consume().unwrap());
        }
        let mut has_digit = false;
        while let Some(cur) = self.peek_cur_ch() {
            if cur.is_ascii_digit() {
                has_digit = true;
                num.push(self.consume().unwrap());
            } else if cur == '_' {
                num.push(self.consume().unwrap());
            } else {
                break;
            }
        }
        if has_digit {
            Ok(self.emit_singleline_token(RatioLit, &num))
        } else {
            let token = self.emit_singleline_token(RatioLit, &num);
            Err(LexError::syntax_error(
                line!() as usize,
                token.loc(),
                switch_lang!(
                    "japanese" => format!("`{}`は無効な十進数リテラルです", &token.content),
                    "simplified_chinese" => format!("`{}`是无效的十进制字面量", &token.content),
                    "traditional_chinese" => format!("`{}`是無效的十進位字面量", &token.content),
                    "english" => format!("`{}` is invalid decimal literal", &token.content),
                ),
                None,
            ))
        }
    }

    /// `_` will be removed at compiletime
    fn lex_num(&mut self, first_ch: char) -> LexResult<Token> {
        let mut num = first_ch.to_string();
        while let Some(ch) = self.peek_cur_ch() {
            match ch {
                // `.` may be a dot operator, don't consume
                '.' => {
                    return self.lex_num_dot(num);
                }
                n if n.is_ascii_digit() || n == '_' => {
                    num.push(self.consume().unwrap());
                }
                'b' | 'B' => {
                    if num == "0" && self.peek_next_ch().is_some_and(|c| c.is_ascii_digit()) {
                        num.push(self.consume().unwrap());
                        return self.lex_bin(num);
                    } else {
                        break;
                    }
                }
                'o' | 'O' => {
                    if num == "0" && self.peek_next_ch().is_some_and(|c| c.is_ascii_digit()) {
                        num.push(self.consume().unwrap());
                        return self.lex_oct(num);
                    } else {
                        break;
                    }
                }
                'x' | 'X' => {
                    if num == "0" && self.peek_next_ch().is_some_and(|c| c.is_ascii_hexdigit()) {
                        num.push(self.consume().unwrap());
                        return self.lex_hex(num);
                    } else {
                        break;
                    }
                }
                c if Self::is_valid_continue_symbol_ch(c) => {
                    // exponent (e.g. 10e+3, 245e5, 25E5)
                    if Self::is_exponent_start(c, self.peek_next_ch()) {
                        return self.lex_exponent(num);
                    } else {
                        // IntLit * Symbol(e.g. 3x + 1)
                        break;
                    }
                }
                _ => {
                    break;
                }
            }
        }
        let kind = if num.starts_with('-') && !Self::is_zero(&num) {
            IntLit
        } else {
            NatLit
        };
        Ok(self.emit_singleline_token(kind, &num))
    }

    /// number '.' ~~
    /// Possibility: RatioLit or Int/NatLit call
    fn lex_num_dot(&mut self, mut num: String) -> LexResult<Token> {
        match self.peek_next_ch() {
            // RatioLit
            Some(n) if n.is_ascii_digit() && !self.prev_token.is(Dot) => {
                num.push(self.consume().unwrap());
                self.lex_ratio(num)
            }
            // method call of IntLit
            // or range operator (e.g. 1..)
            Some(c) if Self::is_valid_continue_symbol_ch(c) || c == '.' => {
                let kind = if num.starts_with('-') && !Self::is_zero(&num) {
                    IntLit
                } else {
                    NatLit
                };
                Ok(self.emit_singleline_token(kind, &num))
            }
            Some('_') => {
                self.consume();
                let token = self.emit_singleline_token(Illegal, &(num + "_"));
                Err(LexError::simple_syntax_error(0, token.loc()))
            }
            // RatioLit without zero (e.g. 3.)
            _ => {
                num.push(self.consume().unwrap());
                self.lex_ratio(num)
            }
        }
    }

    fn lex_bin(&mut self, mut num: String) -> LexResult<Token> {
        while let Some(cur) = self.peek_cur_ch() {
            if cur == '0' || cur == '1' || cur == '_' {
                num.push(self.consume().unwrap());
            } else {
                break;
            }
        }
        Ok(self.emit_singleline_token(BinLit, &num))
    }

    fn lex_oct(&mut self, mut num: String) -> LexResult<Token> {
        while let Some(cur) = self.peek_cur_ch() {
            if matches!(cur, '0'..='7') || cur == '_' {
                num.push(self.consume().unwrap());
            } else {
                break;
            }
        }
        Ok(self.emit_singleline_token(OctLit, &num))
    }

    fn lex_hex(&mut self, mut num: String) -> LexResult<Token> {
        while let Some(cur) = self.peek_cur_ch() {
            if cur.is_ascii_hexdigit() || cur == '_' {
                num.push(self.consume().unwrap());
            } else {
                break;
            }
        }
        Ok(self.emit_singleline_token(HexLit, &num))
    }

    /// int_part_and_point must be like `12.`
    fn lex_ratio(&mut self, intpart_and_point: String) -> LexResult<Token> {
        let mut num = intpart_and_point;
        while let Some(cur) = self.peek_cur_ch() {
            if cur.is_ascii_digit() || cur == '_' {
                num.push(self.consume().unwrap());
            } else if Self::is_exponent_start(cur, self.peek_next_ch()) {
                return self.lex_exponent(num);
            } else {
                break;
            }
        }
        Ok(self.emit_singleline_token(RatioLit, &num))
    }

    fn lex_symbol(&mut self, first_ch: char) -> LexResult<Token> {
        let mut cont = first_ch.to_string();
        while let Some(c) = self.peek_cur_ch() {
            if Self::is_valid_continue_symbol_ch(c) {
                cont.push(self.consume().unwrap());
            } else {
                break;
            }
        }
        if let Some('!') = self.peek_cur_ch() {
            cont.push(self.consume().unwrap());
        }
        if cont.is_empty() {
            let token =
                self.emit_singleline_token(Illegal, &self.peek_cur_ch().unwrap().to_string());
            return Err(LexError::compiler_bug(
                0,
                token.loc(),
                fn_name_full!(),
                line!(),
            ));
        }
        // dot: scalar product, cross: vector product
        // An alphabetical operator can also declare as a function, so checking is necessary
        // e.g. and(true, true, true) = true
        let kind = match &cont[..] {
            "and" => AndOp,
            "as" => As,
            "or" => OrOp,
            "in" => InOp,
            "notin" => NotInOp,
            "contains" => ContainsOp,
            "is!" => IsOp,
            "isnot!" => IsNotOp,
            "ref" => RefOp,
            "ref!" => RefMutOp,
            // これらはリテラルというより定数だが便宜的にリテラルということにしておく
            "True" | "False" => BoolLit,
            "None" => NoneLit,
            "Ellipsis" => EllipsisLit,
            "Inf" => InfLit,
            "_" => UBar,
            _ => Symbol,
        };
        Ok(self.emit_singleline_token(kind, &cont))
    }

    fn str_line_break_error(token: Token, line: usize) -> LexError {
        LexError::syntax_error(
            line,
            token.loc(),
            switch_lang!(
                "japanese" => "文字列が閉じられていません: 行末までに`\"`がありません",
                "simplified_chinese" => "字符串没有闭合: 行尾之前缺少`\"`",
                "traditional_chinese" => "字串沒有閉合: 行尾之前缺少`\"`",
                "english" => "the string is not closed: there is no `\"` before the end of the line",
            ),
            Some(
                switch_lang!(
                    "japanese" => "文字列の中で改行するには`\\n`と書きます。複数行にわたる文字列は`\"\"\"`で囲みます",
                    "simplified_chinese" => "字符串中的换行写作`\\n`；跨多行的字符串用`\"\"\"`括起来",
                    "traditional_chinese" => "字串中的換行寫作`\\n`；跨多行的字串用`\"\"\"`括起來",
                    "english" => "write a line break inside a string as `\\n`; enclose a string of several lines in `\"\"\"`",
                )
                .into(),
            ),
        )
    }

    /// Whether a `\{` is open, with or without braces open inside of it.
    fn in_interpolation(&self) -> bool {
        self.interpol_stack.len() > 1
    }

    /// Notes that the escape sequence that ends before the cursor is invalid, and
    /// lets the string go on: to stop there would have the rest of it read as code,
    /// and its closing quote as the start of a string that never ends.
    fn defer_invalid_escape(&mut self, ch: char, len: usize) {
        let start = self.cursor.saturating_sub(len);
        let line_start = self.chars[..start]
            .iter()
            .rposition(|c| *c == '\n')
            .map_or(0, |i| i + 1);
        let content: String = self.chars[start..self.cursor].iter().collect();
        let token = Token::new(
            Illegal,
            content,
            self.lineno_token_starts + 1,
            (start - line_start) as u32,
        );
        self.deferred_errs
            .push(Self::invalid_escape_error(ch, token));
    }

    /// The two digits of `\xNN`, the `\x` being consumed.
    fn lex_hex_escape(&mut self, s: &mut String) {
        let mut hex = String::new();
        while hex.len() < 2 && self.peek_cur_ch().is_some_and(|c| c.is_ascii_hexdigit()) {
            hex.push(self.consume().unwrap());
        }
        if hex.len() == 2 {
            s.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
        } else {
            // the character that is not a digit belongs to the string
            let bad = self.peek_cur_ch().unwrap_or('x');
            self.defer_invalid_escape(bad, 2 + hex.len());
        }
    }

    fn invalid_escape_error(ch: char, token: Token) -> LexError {
        LexError::syntax_error(
            line!() as usize,
            token.loc(),
            switch_lang!(
                "japanese" => format!("不正なエスケープシーケンスです: \\{ch}"),
                "simplified_chinese" => format!("不合法的转义序列: \\{ch}"),
                "traditional_chinese" => format!("不合法的轉義序列: \\{ch}"),
                "english" => format!("illegal escape sequence: \\{ch}"),
            ),
            None,
        )
    }

    fn unclosed_string_error(token: Token, by: &str, line: usize) -> LexError {
        // A `"""`/`\'\'\'` string can be closed on a following line, so report it as
        // incomplete input (ExpectNextLine); a single-quote string cannot
        let multiline = by.chars().count() >= 3;
        let by = if by.is_empty() {
            "".to_string()
        } else {
            switch_lang!(
                "japanese" => format!("{by}によって"),
                "simplified_chinese" => format!("{by}关"),
                "traditional_chinese" => format!("{by}关"),
                "english" => format!("by {by}"),
            )
        };
        let desc = switch_lang!(
            "japanese" => format!("文字列が{by}閉じられていません"),
            "simplified_chinese" => format!("字符串没有被{by}闭"),
            "traditional_chinese" => format!("字符串没有被{by}闭"),
            "english" => format!("the string is not closed {by}"),
        );
        if multiline {
            LexError::incomplete_input_error(line, token.loc(), desc, None)
        } else {
            LexError::syntax_error(line, token.loc(), desc, None)
        }
    }

    fn unclosed_interpol_error(token: Token) -> LexError {
        LexError::syntax_error(
            line!() as usize,
            token.loc(),
            switch_lang!(
                "japanese" => "文字列内の補間が閉じられていません",
                "simplified_chinese" => "字符串内的插值没有被闭",
                "traditional_chinese" => "字符串內的插值沒有被閉",
                "english" => "the interpolation in the string is not closed",
            ),
            None,
        )
    }

    fn invalid_unicode_character(&mut self, s: &str) -> LexError {
        let token = self.emit_singleline_token(Illegal, s);
        LexError::syntax_error(
            line!() as usize,
            token.loc(),
            switch_lang!(
                "japanese" => "不正なユニコード文字(双方向オーバーライド)が文字列中に使用されています",
                "simplified_chinese" => "注释中使用了非法的unicode字符（双向覆盖）",
                "traditional_chinese" => "註釋中使用了非法的unicode字符（雙向覆蓋）",
                "english" => "invalid unicode character (bi-directional override) in string literal",
            ),
            None,
        )
    }

    fn lex_single_str(&mut self) -> LexResult<Token> {
        let mut s = "\"".to_string();
        while let Some(c) = self.peek_cur_ch() {
            match c {
                '\n' => {
                    let token = self.emit_singleline_token(Illegal, &s);
                    return if self.in_interpolation() {
                        Err(Self::unclosed_interpol_error(token))
                    } else {
                        // what is open at the end of the line is the string
                        Err(Self::str_line_break_error(token, line!() as usize))
                    };
                }
                '"' => {
                    s.push(self.consume().unwrap());
                    let raw = self.raw_since_token_start();
                    let token = self.emit_singleline_token(StrLit, &s).with_raw(raw);
                    return Ok(token);
                }
                _ => {
                    let c = self.consume().unwrap();
                    if c == '\\' {
                        let next_c = self.consume().unwrap();
                        match next_c {
                            '{' => {
                                s.push_str("\\{");
                                self.interpol_stack.push(Interpolation::SingleLine);
                                // `\{` opens an enclosure that `}` closes, and
                                // `}` is counted below whichever it turns out
                                // to be; without this the interpolation would
                                // leave the count one short and newlines would
                                // stop being swallowed by the brackets around
                                // the string
                                self.enclosure_level += 1;
                                let raw = self.raw_since_token_start();
                                let token =
                                    self.emit_singleline_token(StrInterpLeft, &s).with_raw(raw);
                                return Ok(token);
                            }
                            '0' => s.push('\0'),
                            'r' => s.push('\r'),
                            'n' => s.push('\n'),
                            'x' => {
                                let mut hex = String::new();
                                for _ in 0..2 {
                                    let c = self.consume().unwrap();
                                    if c.is_ascii_hexdigit() {
                                        hex.push(c);
                                    } else {
                                        let token = self.emit_singleline_token(Illegal, &s);
                                        return Err(Self::invalid_escape_error(c, token));
                                    }
                                }
                                s.push(
                                    char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap(),
                                );
                            }
                            '\'' => s.push('\''),
                            '"' => s.push('"'),
                            't' => s.push_str("    "), // tab is invalid, so changed into 4 whitespace
                            '\\' => s.push('\\'),
                            _ => {
                                let token =
                                    self.emit_singleline_token(Illegal, &format!("\\{next_c}"));
                                return Err(Self::invalid_escape_error(next_c, token));
                            }
                        }
                    } else {
                        s.push(c);
                        if Self::is_bidi(c) {
                            return Err(self.invalid_unicode_character(&s));
                        }
                    }
                }
            }
        }
        let token = self.emit_singleline_token(Illegal, &s);
        Err(Self::unclosed_string_error(token, "\"", line!() as usize))
    }

    fn lex_multi_line_str(&mut self, quote: Quote) -> LexResult<Token> {
        let col_begin = self.col_token_starts;
        let mut s = quote.quotes().to_string();
        while let Some(c) = self.peek_cur_ch() {
            if c == quote.char() {
                let c = self.consume().unwrap();
                let next_c = self.peek_cur_ch();
                let aft_next_c = self.peek_next_ch();
                if next_c.is_none() {
                    let token = self.emit_multiline_token(Illegal, col_begin, &s);
                    return Err(Self::unclosed_string_error(
                        token,
                        quote.quotes(),
                        line!() as usize,
                    ));
                }
                if aft_next_c.is_none() {
                    s.push(self.consume().unwrap());
                    let token = self.emit_multiline_token(Illegal, col_begin, &s);
                    return Err(Self::unclosed_string_error(
                        token,
                        quote.quotes(),
                        line!() as usize,
                    ));
                }
                if next_c.unwrap() == quote.char() && aft_next_c.unwrap() == quote.char() {
                    self.consume().unwrap();
                    self.consume().unwrap();
                    s.push_str(quote.quotes());
                    let raw = self.raw_since_token_start();
                    let token =
                        self.emit_raw_multiline_token(quote.token_kind(), col_begin, &s, raw);
                    return Ok(token);
                }
                // else unclosed_string_error
                s.push(c);
            } else {
                let c = self.consume().unwrap();
                match c {
                    '\\' => {
                        let next_c = self.consume().unwrap();
                        match next_c {
                            '{' => {
                                s.push_str("\\{");
                                self.interpol_stack.push(Interpolation::MultiLine(quote));
                                self.enclosure_level += 1;
                                let raw = self.raw_since_token_start();
                                let token = self.emit_raw_multiline_token(
                                    StrInterpLeft,
                                    col_begin,
                                    &s,
                                    raw,
                                );
                                return Ok(token);
                            }
                            '0' => s.push('\0'),
                            'r' => s.push('\r'),
                            '\'' => s.push('\''),
                            '\"' => s.push('\"'),
                            't' => s.push_str("    "), // tab is invalid, so changed into 4 whitespace
                            '\\' => s.push('\\'),
                            'n' => s.push('\n'),
                            '\n' => {
                                self.lineno_token_starts += 1;
                                self.col_token_starts = 0;
                                continue;
                            }
                            _ => {
                                let token = self.emit_multiline_token(
                                    Illegal,
                                    col_begin,
                                    &format!("\\{next_c}"),
                                );
                                return Err(Self::invalid_escape_error(next_c, token));
                            }
                        }
                    }
                    '\n' => {
                        self.lineno_token_starts += 1;
                        self.col_token_starts = 0;
                        s.push('\n');
                    }
                    _ => {
                        s.push(c);
                        if Self::is_bidi(c) {
                            return Err(self.invalid_unicode_character(&s));
                        }
                    }
                }
            }
        }
        let token = self.emit_multiline_token(Illegal, col_begin, &s);
        if !self.in_interpolation() {
            Err(Self::unclosed_string_error(
                token,
                quote.quotes(),
                line!() as usize,
            ))
        } else {
            Err(Self::unclosed_interpol_error(token))
        }
    }

    /// e.g. `}aaa"`, `}aaa{`
    fn lex_interpolation_mid(&mut self) -> LexResult<Token> {
        let mut s = "}".to_string();
        while let Some(c) = self.peek_cur_ch() {
            match c {
                '\n' => match self.interpol_stack.last().unwrap() {
                    Interpolation::MultiLine(_) => {
                        self.lineno_token_starts += 1;
                        self.col_token_starts = 0;
                        self.consume().unwrap();
                        s.push('\n');
                    }
                    Interpolation::SingleLine => {
                        if self.peek_next_ch().is_some() {
                            let token = self.emit_singleline_token(Illegal, &s);
                            return Err(Self::str_line_break_error(token, line!() as usize));
                        } else {
                            let token = self.emit_singleline_token(Illegal, &s);
                            return Err(Self::unclosed_string_error(token, "", line!() as usize));
                        }
                    }
                    Interpolation::Not => {
                        let token = self.emit_singleline_token(Illegal, &s);
                        return Err(Self::unclosed_interpol_error(token));
                    }
                },
                '"' | '\'' => {
                    let c = self.consume().unwrap();
                    match self.interpol_stack.last().copied().unwrap() {
                        Interpolation::MultiLine(quote) => {
                            let next_c = self.peek_cur_ch();
                            let aft_next_c = self.peek_next_ch();
                            if next_c.is_none() {
                                self.interpol_stack.pop();
                                s.push(c);
                                let token = self.emit_singleline_token(Illegal, &s);
                                return Err(Self::unclosed_string_error(
                                    token,
                                    quote.quotes(),
                                    line!() as usize,
                                ));
                            }
                            if aft_next_c.is_none() {
                                self.interpol_stack.pop();
                                s.push(c);
                                s.push(self.consume().unwrap());
                                let token = self.emit_singleline_token(Illegal, &s);
                                return Err(Self::unclosed_string_error(
                                    token,
                                    quote.quotes(),
                                    line!() as usize,
                                ));
                            }
                            if next_c.unwrap() == quote.char()
                                && aft_next_c.unwrap() == quote.char()
                            {
                                self.interpol_stack.pop();
                                self.consume().unwrap();
                                self.consume().unwrap();
                                s.push_str(quote.quotes());
                                let raw = self.raw_since_token_start();
                                let token =
                                    self.emit_singleline_token(StrInterpRight, &s).with_raw(raw);
                                return Ok(token);
                            }
                            // else unclosed_string_error
                        }
                        Interpolation::SingleLine => {
                            self.interpol_stack.pop();
                            s.push(c);
                            let raw = self.raw_since_token_start();
                            let token =
                                self.emit_singleline_token(StrInterpRight, &s).with_raw(raw);
                            return Ok(token);
                        }
                        Interpolation::Not => {}
                    }
                }
                _ => {
                    let c = self.consume().unwrap();
                    if c == '\\' {
                        let next_c = self.consume().unwrap();
                        match next_c {
                            '{' => {
                                s.push_str("\\{");
                                // this fragment closed one interpolation and
                                // opened the next, so it takes back the count
                                // the `}` gave up
                                self.enclosure_level += 1;
                                let raw = self.raw_since_token_start();
                                let token =
                                    self.emit_singleline_token(StrInterpMid, &s).with_raw(raw);
                                return Ok(token);
                            }
                            '0' => s.push('\0'),
                            'r' => s.push('\r'),
                            'n' => s.push('\n'),
                            '\'' => s.push('\''),
                            '"' => s.push('"'),
                            't' => s.push_str("    "), // tab is invalid, so changed into 4 whitespace
                            '\\' => s.push('\\'),
                            _ => {
                                let token =
                                    self.emit_singleline_token(Illegal, &format!("\\{next_c}"));
                                return Err(Self::invalid_escape_error(next_c, token));
                            }
                        }
                    } else {
                        s.push(c);
                        if Self::is_bidi(c) {
                            return Err(self.invalid_unicode_character(&s));
                        }
                    }
                }
            }
        }
        let token = self.emit_singleline_token(Illegal, &s);
        Err(Self::unclosed_string_error(token, "", line!() as usize))
    }

    fn lex_raw_ident(&mut self) -> LexResult<Token> {
        let mut s = "\'".to_string();
        while let Some(c) = self.peek_cur_ch() {
            match c {
                '\n' => {
                    let token = self.emit_singleline_token(Illegal, &s);
                    return Err(LexError::simple_syntax_error(line!() as usize, token.loc()));
                }
                '\'' => {
                    s.push(self.consume().unwrap());
                    if self.peek_cur_ch() == Some('!') {
                        s.push(self.consume().unwrap());
                    }
                    let token = self.emit_singleline_token(Symbol, &s);
                    return Ok(token);
                }
                _ => {
                    let c = self.consume().unwrap();
                    s.push(c);
                    if Self::is_bidi(c) {
                        return Err(self.invalid_unicode_character(&s));
                    }
                }
            }
        }
        let token = self.emit_singleline_token(Illegal, &s);
        Err(LexError::syntax_error(
            line!() as usize,
            token.loc(),
            switch_lang!(
                "japanese" => "raw識別子が'によって閉じられていません",
                "simplified_chinese" => "raw标识符没有被'关闭",
                "traditional_chinese" => "raw標誌符沒有被'關閉",
                "english" => "raw identifier is not closed by '",
            ),
            None,
        ))
    }
}

impl Iterator for Lexer /*<'a>*/ {
    type Item = LexResult<Token>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.prev_token.is(TokenKind::EOF) {
            return None;
        }
        let indent_dedent = self.lex_space_indent_dedent();
        if indent_dedent.is_some() {
            return indent_dedent;
        }
        while let Some('#') = self.peek_cur_ch() {
            let comment = if let Some('[') = self.peek_next_ch() {
                self.lex_multi_line_comment()
            } else {
                self.lex_comment()
            };
            match comment {
                // the real token is read by the next call
                Ok(Some(token)) => return Some(Ok(token)),
                // Spaces up to the end of the line, or to another comment, are nothing.
                // Spaces before code are still the error they were (`x = #[ c ]# 1`):
                // `erg fmt` counts on the compiler rejecting what it rejected.
                Ok(None) => {
                    let spaces = self.chars[self.cursor..]
                        .iter()
                        .take_while(|c| **c == ' ')
                        .count();
                    if matches!(
                        self.chars.get(self.cursor + spaces),
                        None | Some('\n' | '#')
                    ) {
                        self.cursor += spaces;
                        self.col_token_starts += spaces as u32;
                    }
                }
                Err(e) => return Some(Err(e)),
            }
        }
        if let Some(op) = self.augmented_assign_op() {
            let name = if self.prev_token.is(Symbol) {
                self.prev_token.content.clone()
            } else {
                "a".into()
            };
            let assign = format!("{op}=");
            self.cursor += assign.len();
            let token = self.emit_singleline_token(Illegal, &assign);
            return Some(Err(LexError::augmented_assign_error(
                line!() as usize,
                token.loc(),
                op,
                &name,
            )));
        }
        // the token starts here; string lexers read this back to recover the
        // source text their `content` has already decoded away
        self.token_start_cursor = self.cursor;
        match self.consume() {
            Some('(') => {
                self.enclosure_level += 1;
                self.accept(LParen, "(")
            }
            Some(')') => {
                self.enclosure_level = self.enclosure_level.saturating_sub(1);
                self.accept(RParen, ")")
            }
            Some('[') => {
                self.enclosure_level += 1;
                self.accept(LSqBr, "[")
            }
            Some(']') => {
                self.enclosure_level = self.enclosure_level.saturating_sub(1);
                self.accept(RSqBr, "]")
            }
            Some('{') => {
                self.enclosure_level += 1;
                if self.in_interpolation() {
                    // its `}` closes it, not the interpolation
                    self.interpol_stack.push(Interpolation::Not);
                }
                self.accept(LBrace, "{")
            }
            Some('}') => {
                self.enclosure_level = self.enclosure_level.saturating_sub(1);
                if self.interpol_stack.last().unwrap().is_in() {
                    Some(self.lex_interpolation_mid())
                } else {
                    if self.in_interpolation() {
                        self.interpol_stack.pop();
                    }
                    self.accept(RBrace, "}")
                }
            }
            Some('<') => match self.peek_cur_ch() {
                Some('.') => {
                    self.consume();
                    if let Some('.') = self.peek_cur_ch() {
                        self.consume();
                        match self.peek_cur_ch() {
                            Some('<') => {
                                self.consume();
                                self.accept(Open, "<..<")
                            }
                            _ => self.accept(LeftOpen, "<.."),
                        }
                    } else {
                        let token = self.emit_singleline_token(Illegal, "<.");
                        Some(Err(LexError::syntax_error(
                            line!() as usize,
                            token.loc(),
                            switch_lang!(
                                "japanese" => "<.という演算子はありません",
                                "simplified_chinese" => "没有这样的运算符: <.",
                                "traditional_chinese" => "沒有這樣的運算符: <.",
                                "english" => "no such operator: <.",
                            ),
                            None,
                        )))
                    }
                }
                Some('-') => {
                    self.consume();
                    self.accept(Inclusion, "<-")
                }
                Some('=') => {
                    self.consume();
                    self.accept(LessEq, "<=")
                }
                Some('<') => {
                    self.consume();
                    self.accept(Shl, "<<")
                }
                Some(':') => {
                    self.consume();
                    self.accept(SubtypeOf, "<:")
                }
                _ => self.accept(Less, "<"),
            },
            Some('>') => match self.peek_cur_ch() {
                Some('=') => {
                    self.consume();
                    self.accept(GreEq, ">=")
                }
                Some('>') => {
                    self.consume();
                    self.accept(Shr, ">>")
                }
                _ => self.accept(Gre, ">"),
            },
            Some('.') => match self.peek_cur_ch() {
                Some('.') => {
                    self.consume();
                    match self.peek_cur_ch() {
                        Some('<') => {
                            self.consume();
                            self.accept(RightOpen, "..<")
                        }
                        Some('.') => {
                            self.consume();
                            self.accept(EllipsisLit, "...")
                        }
                        _ => self.accept(Closed, ".."),
                    }
                }
                // prev_token can be a receiver => TupleAttribute (e.g. t.0)
                // else: RatioLit (e.g. .0)
                Some(c) if c.is_ascii_digit() && !self.prev_can_be_receiver() => {
                    Some(self.lex_ratio(".".into()))
                }
                _ => self.accept(Dot, "."),
            },
            Some(',') => self.accept(Comma, ","),
            Some(':') => match self.peek_cur_ch() {
                Some(':') => {
                    self.consume();
                    self.accept(DblColon, "::")
                }
                Some('=') => {
                    self.consume();
                    self.accept(Walrus, ":=")
                }
                Some('>') => {
                    self.consume();
                    self.accept(SupertypeOf, ":>")
                }
                _ => self.accept(Colon, ":"),
            },
            Some(';') => self.accept(Semi, ";"),
            Some('&') => {
                if let Some('&') = self.peek_cur_ch() {
                    self.consume();
                    self.accept(BitAnd, "&&")
                } else {
                    // let kind = if self.is_bin_position().unwrap() { Amper } else { PreAmp };
                    self.accept(Amper, "&")
                }
            }
            Some('|') => match self.peek_cur_ch() {
                Some('|') => {
                    self.consume();
                    self.accept(BitOr, "||")
                }
                Some('>') => {
                    self.consume();
                    self.accept(Pipe, "|>")
                }
                _ => self.accept(VBar, "|"),
            },
            Some('^') => {
                if let Some('^') = self.peek_cur_ch() {
                    self.consume();
                    self.accept(BitXor, "^^")
                } else {
                    self.accept(Caret, "^")
                }
            }
            Some('~') => self.accept(PreBitNot, "~"),
            // TODO:
            Some('$') => self.deny_feature("$", "shared variables"),
            Some('@') => self.accept(AtSign, "@"),
            Some('=') => match self.peek_cur_ch() {
                Some('=') => {
                    self.consume();
                    self.accept(DblEq, "==")
                }
                Some('>') => {
                    self.consume();
                    self.accept(ProcArrow, "=>")
                }
                _ => self.accept(Assign, "="),
            },
            Some('!') => {
                if let Some('=') = self.peek_cur_ch() {
                    self.consume();
                    self.accept(NotEq, "!=")
                } else {
                    self.accept(Mutate, "!")
                }
            }
            Some('?') => self.accept(Try, "?"),
            Some('+') => {
                let kind = match self.op_fix() {
                    Some(OpFix::Infix) => Plus,
                    Some(OpFix::Prefix) => PrePlus,
                    _ => {
                        let token = self.emit_singleline_token(Illegal, "+");
                        return Some(Err(LexError::simple_syntax_error(0, token.loc())));
                    }
                };
                self.accept(kind, "+")
            }
            Some('-') => match self.peek_cur_ch() {
                Some('>') => {
                    self.consume();
                    self.accept(FuncArrow, "->")
                }
                _ => {
                    match self.op_fix() {
                        Some(OpFix::Infix) => self.accept(Minus, "-"),
                        Some(OpFix::Prefix) => {
                            // IntLit (negative number)
                            if self
                                .peek_cur_ch()
                                .map(|t| t.is_ascii_digit())
                                .unwrap_or(false)
                            {
                                Some(self.lex_num('-'))
                            } else {
                                self.accept(PreMinus, "-")
                            }
                        }
                        _ => {
                            let token = self.emit_singleline_token(Illegal, "-");
                            Some(Err(LexError::simple_syntax_error(0, token.loc())))
                        }
                    }
                }
            },
            Some('*') => match self.peek_cur_ch() {
                Some('*') => {
                    self.consume();
                    let kind = match self.op_fix_of(2) {
                        Some(OpFix::Infix) => Pow,
                        Some(OpFix::Prefix) => PreDblStar,
                        _ => {
                            let token = self.emit_singleline_token(Illegal, "*");
                            return Some(Err(LexError::simple_syntax_error(0, token.loc())));
                        }
                    };
                    self.accept(kind, "**")
                }
                _ => {
                    let kind = match self.op_fix() {
                        Some(OpFix::Infix) => Star,
                        Some(OpFix::Prefix) => PreStar,
                        _ => {
                            let token = self.emit_singleline_token(Illegal, "*");
                            return Some(Err(LexError::simple_syntax_error(0, token.loc())));
                        }
                    };
                    self.accept(kind, "*")
                }
            },
            Some('/') => match self.peek_cur_ch() {
                Some('/') => {
                    self.consume();
                    self.accept(FloorDiv, "//")
                }
                _ => self.accept(Slash, "/"),
            },
            Some('%') => self.accept(Mod, "%"),
            // Newline
            // 改行記号はLexer新規生成時に全て\nにreplaceしてある
            Some('\n') => {
                if self.enclosure_level > 0 {
                    self.lineno_token_starts += 1;
                    self.col_token_starts = 0;
                    self.next()
                } else {
                    let token = self.emit_singleline_token(Newline, "\n");
                    self.lineno_token_starts += 1;
                    self.col_token_starts = 0;
                    Some(Ok(token))
                }
            }
            Some('\t') => {
                let token = self.emit_singleline_token(Illegal, "\t");
                Some(Err(LexError::syntax_error(
                    line!() as usize,
                    token.loc(),
                    switch_lang!(
                        "japanese" => "タブ文字は使用できません",
                        "simplified_chinese" => "不能将制表符用作空格",
                        "traditional_chinese" => "不能將製表符用作空格",
                        "english" => "cannot use a tab as a space",
                    ),
                    Some(
                        switch_lang!(
                            "japanese" => "スペース( )を使用してください",
                            "simplified_chinese" => "使用空格( )",
                            "traditional_chinese" => "使用空格( )",
                            "english" => "use spaces ( )",
                        )
                        .into(),
                    ),
                )))
            }
            Some('\\') => match self.peek_cur_ch() {
                Some('\n') => {
                    self.cursor += 1;
                    self.lineno_token_starts += 1;
                    self.col_token_starts = 0;
                    self.next()
                }
                // TODO: more description
                Some(other) => {
                    let token = self.emit_singleline_token(Illegal, &format!("\\{other}"));
                    Some(Err(LexError::syntax_error(
                        line!() as usize,
                        token.loc(),
                        switch_lang!(
                            "japanese" => "\\の後に改行以外を置くことはできません",
                            "simplified_chinese" => "不能在\\后面放置除换行符以外的字符",
                            "traditional_chinese" => "不能在\\後面放置除換行符以外的字符",
                            "english" => "cannot put anything other than line breaks after \\",
                        ),
                        None,
                    )))
                }
                None => {
                    let token = self.emit_singleline_token(Illegal, "\\");
                    Some(Err(LexError::simple_syntax_error(
                        line!() as usize,
                        token.loc(),
                    )))
                }
            },
            // Single StrLit and Multi-line StrLit
            Some('\"') => {
                let c = self.peek_cur_ch();
                let next_c = self.peek_next_ch();
                match (c, next_c) {
                    (None, _) => {
                        let token = self.emit_singleline_token(Illegal, "\"");
                        Some(Err(LexError::syntax_error(
                            line!() as usize,
                            token.loc(),
                            switch_lang!(
                                "japanese" => "文字列が\"によって閉じられていません",
                                "simplified_chinese" => "字符串没有被\"关闭",
                                "traditional_chinese" => "字符串没有被\"关闭",
                                "english" => "the string is not closed by \"",
                            ),
                            None,
                        )))
                    }
                    (Some('"'), Some('"')) => {
                        self.consume(); // consume second '"'
                        self.consume(); // consume third '"'
                        Some(self.lex_multi_line_str(Quote::Double))
                    }
                    (Some('"'), None) => {
                        self.consume(); // consume second '"'
                        let token = self.emit_singleline_token(StrLit, "\"\"");
                        Some(Ok(token))
                    }
                    _ => Some(self.lex_single_str()),
                }
            }
            Some('\'') => {
                let c = self.peek_cur_ch();
                let next_c = self.peek_next_ch();
                match (c, next_c) {
                    (None, _) => {
                        let token = self.emit_singleline_token(Illegal, "'");
                        Some(Err(LexError::syntax_error(
                            line!() as usize,
                            token.loc(),
                            switch_lang!(
                                "japanese" => "raw識別子が'によって閉じられていません",
                                "simplified_chinese" => "raw識別子没被'关闭",
                                "traditional_chinese" => "raw識別字沒被'關閉",
                                "english" => "raw identifier is not ended with '",
                            ),
                            None,
                        )))
                    }
                    (Some('\''), Some('\'')) => {
                        self.consume(); // consume second '
                        self.consume(); // consume third '
                        Some(self.lex_multi_line_str(Quote::Single))
                    }
                    (Some('\''), _) => {
                        self.consume(); // consume second '\''
                        let token = self.emit_singleline_token(Illegal, "''");
                        Some(Err(LexError::simple_syntax_error(0, token.loc())))
                    }
                    _ => Some(self.lex_raw_ident()),
                }
            }
            // Symbolized operators (シンボル化された演算子)
            // e.g. `-`(l, r) == __sub__(1, r) == l - r
            Some('`') => {
                let mut op = "".to_string();
                while let Some(c) = self.consume() {
                    if c == '`' {
                        if Self::is_definable_operator(&op[..]) {
                            op.insert(0, '`');
                            op.push('`');
                            return self.accept(Symbol, &op);
                        } else {
                            let token = self.emit_singleline_token(Illegal, &op);
                            let hint = if op.contains('+') {
                                Some(
                                    switch_lang!(
                                        "japanese" => "二項演算子の+は`_+_`、単項演算子の+は`+_`です",
                                        "simplified_chinese" => "二元运算符+是`_+_`，一元运算符+是`+_`",
                                        "traditional_chinese" => "二元運算符+是`_+_`，一元運算符+是`+_`",
                                        "english" => "the binary operator + is `_+_`, the unary operator + is `+_`",
                                    ).into(),
                                )
                            } else {
                                None
                            };
                            return Some(Err(LexError::syntax_error(
                                line!() as usize,
                                token.loc(),
                                switch_lang!(
                                    "japanese" => format!("`{}`は存在しないか、ユーザー定義できません", &token.content),
                                    "simplified_chinese" => format!("`{}`不存在或不能由用户定义", &token.content),
                                    "traditional_chinese" => format!("`{}`不存在或不能由用戶定義", &token.content),
                                    "english" => format!("`{}` does not exist or cannot be defined by user", &token.content),
                                ),
                                hint,
                            )));
                        }
                    }
                    op.push(c);
                }
                let token = self.emit_singleline_token(Illegal, &op);
                Some(Err(LexError::syntax_error(
                    line!() as usize,
                    token.loc(),
                    switch_lang!(
                        "japanese" => "バッククォート(`)が閉じられていません",
                        "simplified_chinese" => "反引号(`)未关闭",
                        "traditional_chinese" => "反引號(`)未關閉",
                        "english" => "back quotes (`) not closed",
                    ),
                    None,
                )))
            }
            // IntLit (or Bin/Oct/Hex) or RatioLit
            Some(n) if n.is_ascii_digit() => Some(self.lex_num(n)),
            // Symbol (includes '_')
            Some(c) if Self::is_valid_start_symbol_ch(c) => Some(self.lex_symbol(c)),
            // Invalid character (e.g. space-like character)
            Some(invalid) => {
                let token = self.emit_singleline_token(Illegal, &invalid.to_string());
                Some(Err(LexError::syntax_error(
                    line!() as usize,
                    token.loc(),
                    switch_lang!(
                        "japanese" => format!("この文字は使用できません: '{invalid}'"),
                        "simplified_chinese" => format!("无效字符: '{invalid}'"),
                        "traditional_chinese" => format!("無效字符: '{invalid}'"),
                        "english" => format!("invalid character: '{invalid}'"),
                    ),
                    None,
                )))
            }
            None => {
                if self.indent_stack.is_empty() {
                    // HACK: EOF has length, so searchable by ELS
                    self.accept(EOF, "\0")
                } else {
                    self.indent_stack.pop();
                    self.accept(Dedent, "")
                }
            }
        }
    }
}
