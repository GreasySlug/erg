use erg_common::config::ErgConfig;
use erg_common::consts::DEBUG_MODE;
use erg_common::error::MultiErrorDisplay;
use erg_common::io::Input;
use erg_common::spawn::exec_new_thread;
use erg_common::traits::Stream;

use erg_parser::ParserRunner;
use erg_parser::error::{ErrorArtifact, ParseWarnings, ParserRunnerErrors};
use erg_parser::lex::Lexer;

#[test]
fn parse_args() -> Result<(), ()> {
    expect_success("tests/args.er", 0)
}

#[test]
fn parse_containers() -> Result<(), ()> {
    expect_success("tests/containers.er", 0)
}

#[test]
fn parse_dependent() -> Result<(), ()> {
    expect_success("tests/dependent.er", 0)
}

#[test]
fn parse_fib() -> Result<(), ()> {
    expect_success("tests/fib.er", 0)
}

#[test]
fn parse_hello_world() -> Result<(), ()> {
    expect_success("tests/hello_world.er", 0)
}

#[test]
fn parse_simple_if() -> Result<(), ()> {
    expect_success("tests/simple_if.er", 0)
}

#[test]
fn parse_starless_mul() -> Result<(), ()> {
    expect_success("tests/starless_mul.er", 0)
}

#[test]
fn parse_stream() -> Result<(), ()> {
    expect_success("tests/stream.er", 0)
}

#[test]
fn parse_test1_basic_syntax() -> Result<(), ()> {
    expect_success("tests/test1_basic_syntax.er", 0)
}

#[test]
fn parse_test2_advanced_syntax() -> Result<(), ()> {
    expect_success("tests/test2_advanced_syntax.er", 0)
}

#[test]
fn parse_stack() -> Result<(), ()> {
    expect_failure("tests/stack.er", 0, 2)
}

#[test]
fn parse_str_literal() -> Result<(), ()> {
    expect_failure("tests/failed_str_lit.er", 0, 2)
}

#[test]
fn parse_invalid_chunk() -> Result<(), ()> {
    expect_failure("tests/invalid_chunk.er", 0, 60)
}

#[test]
fn parse_invalid_collections() -> Result<(), ()> {
    expect_failure("tests/invalid_collections.er", 0, 27)
}

#[test]
fn parse_invalid_class_definition() -> Result<(), ()> {
    expect_failure("tests/invalid_class_definition.er", 0, 7)
}

#[test]
fn parse_missing_paren() -> Result<(), ()> {
    expect_failure("tests/parse_unmatched_paren.er", 0, 6)
}

#[test]
fn parse_warns() -> Result<(), ()> {
    expect_success("tests/warns.er", 1)
}

fn _parse_test_from_code(
    file_path: &'static str,
) -> Result<ParseWarnings, ErrorArtifact<ParserRunnerErrors>> {
    let input = Input::file(file_path.into());
    let cfg = ErgConfig {
        input: input.clone(),
        py_server_timeout: 100,
        ..ErgConfig::default()
    };
    let lexer = Lexer::new(input.clone());
    let mut parser = ParserRunner::new(cfg);
    match parser.parse_token_stream(lexer.lex().map_err(|(_, errs)| {
        ErrorArtifact::new(
            ParserRunnerErrors::empty(),
            ParserRunnerErrors::convert(&input, errs),
        )
    })?) {
        Ok(artifact) => {
            if DEBUG_MODE {
                println!("{}", artifact.ast);
            }
            Ok(artifact.warns)
        }
        Err(artifact) => {
            if DEBUG_MODE {
                artifact.warns.write_all_stderr();
                artifact.errors.write_all_stderr();
            }
            Err(ErrorArtifact::new(artifact.warns, artifact.errors))
        }
    }
}

fn parse_test_from_code(
    file_path: &'static str,
) -> Result<ParseWarnings, ErrorArtifact<ParserRunnerErrors>> {
    exec_new_thread(move || _parse_test_from_code(file_path), file_path)
}

fn expect_success(file_path: &'static str, num_warns: usize) -> Result<(), ()> {
    match parse_test_from_code(file_path) {
        Ok(warns) => {
            if warns.len() == num_warns {
                Ok(())
            } else {
                println!(
                    "err: number of warnings is not {num_warns} but {}",
                    warns.len()
                );
                Err(())
            }
        }
        Err(_) => Err(()),
    }
}

fn expect_failure(file_path: &'static str, num_warns: usize, num_errs: usize) -> Result<(), ()> {
    match parse_test_from_code(file_path) {
        Ok(_) => Err(()),
        Err(eart) => match (eart.errors.len() == num_errs, eart.warns.len() == num_warns) {
            (true, true) => Ok(()),
            (true, false) => {
                println!(
                    "err: number of warnings is not {num_warns} but {}",
                    eart.warns.len()
                );
                Err(())
            }
            (false, true) => {
                println!(
                    "err: number of errors is not {num_errs} but {}",
                    eart.errors.len()
                );
                Err(())
            }
            (false, false) => {
                println!(
                    "err: number of warnings is not {num_warns} but {}",
                    eart.warns.len()
                );
                println!(
                    "err: number of errors is not {num_errs} but {}",
                    eart.errors.len()
                );
                Err(())
            }
        },
    }
}

#[cfg(test)]
mod code_completeness_tests {
    use erg_common::stdin::CodeCompleteness;
    use erg_parser::parse::check_code_completeness;

    #[test]
    fn test_complete_code() {
        // Simple expressions should be complete
        assert_eq!(check_code_completeness("x = 1"), CodeCompleteness::Complete);
        assert_eq!(check_code_completeness("1 + 2"), CodeCompleteness::Complete);
        assert_eq!(
            check_code_completeness("print! \"hello\""),
            CodeCompleteness::Complete
        );

        // Empty or whitespace-only code is complete
        assert_eq!(check_code_completeness(""), CodeCompleteness::Complete);
        assert_eq!(check_code_completeness("   "), CodeCompleteness::Complete);
    }

    #[test]
    fn test_unclosed_delimiters() {
        // Unclosed brackets
        for src in ["[1, 2,", "(1 + 2", "{a: 1,"] {
            assert_eq!(
                check_code_completeness(src),
                CodeCompleteness::Unclosed,
                "{src:?}"
            );
        }
        // Unclosed multi-line strings
        for src in ["s = \"\"\"", "s = \"\"\"\nabc"] {
            assert_eq!(
                check_code_completeness(src),
                CodeCompleteness::Unclosed,
                "{src:?}"
            );
        }
        // Unclosed (nested) multi-line comments
        for src in ["#[ comment", "#[ a #[ b ]# c"] {
            assert_eq!(
                check_code_completeness(src),
                CodeCompleteness::Unclosed,
                "{src:?}"
            );
        }
    }

    #[test]
    fn test_expects_block() {
        // Block-starting constructs: an indented body is expected on the next line
        for src in ["f x =", "if True:", "for! 0..1, i =>"] {
            assert_eq!(
                check_code_completeness(src),
                CodeCompleteness::ExpectsBlock,
                "{src:?}"
            );
        }
    }

    #[test]
    fn test_decorator_continuation() {
        // A decorator expects a definition at the SAME indent level (a
        // continuation line), not an indented block.
        assert_eq!(
            check_code_completeness("@Inheritable"),
            CodeCompleteness::Continuation
        );
        // One block in, a decorator at EOF is followed by `Dedent, EOF`; it
        // is still a continuation, not a syntax error.
        assert_eq!(
            check_code_completeness("C.\n    @Override"),
            CodeCompleteness::Continuation
        );
        assert_eq!(
            check_code_completeness("C.\n    @Override\n    f self ="),
            CodeCompleteness::ExpectsBlock
        );
    }

    #[test]
    fn test_class_def_may_continue() {
        // The method blocks of a class have to be in the same chunk as its
        // definition, so a buffer ending with a class/patch definition or a
        // method block is kept open (recognized the way the AST linker does).
        for src in [
            "C = Class()",
            "@Inheritable\nC = Class {x = Int}",
            "P3 = Inherit P2, Additional := {z = Int}",
            "P = Patch Int",
            "C.\n    attr = 1",
            "C::\n    f self = 1",
            "C.\n    @Override\n    f self = 1",
            "C = Class()\nC.\n    attr = 1",
        ] {
            assert_eq!(
                check_code_completeness(src),
                CodeCompleteness::MayContinue,
                "{src:?}"
            );
        }
        // a call that merely takes a class as an argument, or a buffer that
        // goes on after the definition, is complete
        for src in ["C = a Class()", "C = Class()\nc = C.new()", "x = 1"] {
            assert_eq!(
                check_code_completeness(src),
                CodeCompleteness::Complete,
                "{src:?}"
            );
        }
    }

    #[test]
    fn test_multiline_buffers() {
        // Buffers that became complete after more lines were added
        for src in [
            "f x =\n    x + 1",
            "s = \"\"\"\nabc\n\"\"\"",
            "#[ a ]#\n1 + 1",
        ] {
            assert_eq!(
                check_code_completeness(src),
                CodeCompleteness::Complete,
                "{src:?}"
            );
        }
    }

    #[test]
    fn test_brackets_in_comments_and_strings() {
        // brackets in comments must not be counted
        assert_eq!(
            check_code_completeness("x = 1 # ("),
            CodeCompleteness::Complete
        );
        // brackets in strings must not be counted
        assert_eq!(
            check_code_completeness("s = \"(\""),
            CodeCompleteness::Complete
        );
        // an escaped backslash must not escape the closing quote
        assert_eq!(
            check_code_completeness("s = \"a\\\\\""),
            CodeCompleteness::Complete
        );
    }
}

#[cfg(test)]
mod regression_tests {
    use erg_common::spawn::exec_new_thread;
    use erg_common::traits::Stream;
    use erg_parser::parse::SimpleParser;

    fn parse_str(code: &'static str) -> Result<String, usize> {
        exec_new_thread(
            move || match SimpleParser::parse(code.to_string()) {
                Ok(artifact) => Ok(artifact.ast.to_string()),
                Err(iart) => Err(iart.errors.len()),
            },
            code,
        )
    }

    /// these inputs used to panic the parser
    #[test]
    fn parse_panic_repros() {
        assert!(parse_str("(f|)").is_err());
        assert!(parse_str("1 + C::\n    x = 1\n").is_err());
    }

    /// these inputs used to be accepted while silently dropping tokens
    #[test]
    fn parse_silently_dropped_exprs() {
        assert!(parse_str("a + b = 1").is_err());
        assert!(parse_str("1 + C.\n    x = 1\n").is_err());
        assert!(parse_str("[1 2]").is_err());
    }

    /// `(1 + 2, 3)` used to be read as `1 + (2, 3)`
    #[test]
    fn parse_operator_in_tuple() {
        for (code, explicit) in [
            ("a = (1 + 2, 3)", "a = ((1 + 2), 3)"),
            ("a = 1 + 2, 3", "a = (1 + 2), 3"),
            ("a = (1 + 2 * 3, 4, 5)", "a = ((1 + 2 * 3), 4, 5)"),
            ("a = (1 == 2, 3 + 4)", "a = ((1 == 2), (3 + 4))"),
            ("a = (1 + 2,)", "a = ((1 + 2),)"),
        ] {
            assert_eq!(parse_str(code), parse_str(explicit), "{code}");
        }
        assert_ne!(parse_str("a = (1 + 2, 3)"), parse_str("a = 1 + (2, 3)"));
        // `(Int or Str, Int) -> Int` used to be a function of one parameter
        for code in [
            "f: (Int or Str, Int) -> Int",
            "f: (Int or List(Int), Int) -> Int",
            "f: (Int, Int or List(Int)) -> Int",
        ] {
            let ast = parse_str(code).unwrap();
            assert!(!ast.contains("or ("), "AST: {ast}");
        }
    }

    /// the errors as (line, column, message)
    fn parse_errs(code: &'static str) -> Vec<(u32, u32, String)> {
        exec_new_thread(
            move || match SimpleParser::parse(code.to_string()) {
                Ok(_) => vec![],
                Err(iart) => iart
                    .errors
                    .iter()
                    .map(|err| {
                        let loc = err.core().loc;
                        (
                            loc.ln_begin().unwrap_or(0),
                            loc.col_begin().unwrap_or(0),
                            err.core().main_message.clone(),
                        )
                    })
                    .collect(),
            },
            code,
        )
    }

    /// a call whose `)` is missing used to be accepted; the error is at its `(`
    #[test]
    fn parse_unclosed_call() {
        for (code, ln, col) in [
            ("print!(1", 1, 6),
            ("print!(1\n", 1, 6),
            ("print!(", 1, 6),
            ("print!(1,", 1, 6),
            ("print!(1, 2", 1, 6),
            ("print!(f(1)", 1, 6),
            ("print!(k := 1", 1, 6),
            ("f(1).g(2", 1, 6),
            ("f(x = x", 1, 1),
            ("[f(]", 1, 2),
            // a newline is not a token inside parentheses
            ("x = 1\nprint!(x\nprint!(2)\n", 2, 6),
            ("print!(\n    1,\n    2\n", 1, 6),
            ("if! True, do!:\n    print!(1\nprint! 2\n", 2, 10),
        ] {
            let errs = parse_errs(code);
            assert_eq!(errs.len(), 1, "{code:?}: {errs:?}");
            assert_eq!((errs[0].0, errs[0].1), (ln, col), "{code:?}: {errs:?}");
            #[cfg(not(any(
                feature = "japanese",
                feature = "simplified_chinese",
                feature = "traditional_chinese"
            )))]
            assert!(errs[0].2.contains("is not closed"), "{code:?}: {errs:?}");
        }
        for code in [
            "print!()",
            "print!(1)",
            "print!(1,)",
            "print!(\n    1,\n    2,\n)\n",
            "print!(f(1), (2))",
        ] {
            assert!(parse_str(code).is_ok(), "{code:?}");
        }
    }

    /// the `)` is there, but the arguments are not separated: the error is at the token
    #[test]
    fn parse_unseparated_args() {
        for (code, col) in [("f(1 2)", 4), ("f(x = 1)", 4), ("f(1, 2 3)", 7)] {
            let errs = parse_errs(code);
            assert_eq!(errs.len(), 1, "{code:?}: {errs:?}");
            assert_eq!(errs[0].1, col, "{code:?}: {errs:?}");
        }
    }

    /// a literal `}` right after an interpolation used to be dropped
    #[test]
    fn parse_str_interp_literal_brace() {
        let ast = parse_str("s = \"\\{1}}\"").unwrap();
        assert!(ast.contains("\"}\""), "AST: {ast}");
    }
}

/// A debug build must not need more than the 2 MiB a thread has by default for these: the
/// functions that recurse for each level have to keep their frames small.
#[test]
fn deep_nesting() {
    let sources = [
        format!("x = {}\n", ["1"; 50].join(" + ")),
        format!("x = 1{}\n", ".succ()".repeat(50)),
        format!("x = {}1{}\n", "(".repeat(30), ")".repeat(30)),
        format!("x = {}1{}\n", "[".repeat(20), "]".repeat(20)),
        format!("f x = x\ny = {}1{}\n", "f(".repeat(16), ")".repeat(16)),
        format!("f = {}1\n", "x -> ".repeat(35)),
    ];
    for src in sources {
        let is_ok = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || erg_parser::parse::SimpleParser::parse(src).is_ok())
            .unwrap()
            .join()
            .unwrap();
        assert!(is_ok);
    }
}

fn lex_errs(src: &str) -> Vec<String> {
    match Lexer::from_str(src.to_string()).lex() {
        Ok(_) => vec![],
        Err((_, errs)) => errs
            .iter()
            .map(|e| e.core().main_message.to_string())
            .collect(),
    }
}

fn parses(src: &str) -> bool {
    erg_parser::parse::SimpleParser::parse(src.to_string()).is_ok()
}

/// A line of spaces or of a comment says nothing about the blocks, however it is indented.
#[test]
fn blank_and_comment_lines_do_not_indent() {
    let sources = [
        "for! 1..2, i =>\n    print! i\n# print! i + 1\n    print! i * 10\n",
        "f x =\n    y = x\n# at column 0\n    y\n",
        "f x =\n    y = x\n        # deeper\n    y\n",
        "f x =\n    y = x\n  # at 2 in a block of 4\n    y\n",
        "f x =\n    y = x\n  #[ a block comment ]#\n    y\n",
        "f x =\n    y = x\n#[ of\n several lines ]#  \n    y\n",
        "f x =\n    y = x\n  \n    y\n",
        "f x =\n    y = x\n      \n    y\n",
        "C = Class()\nC.\n    f self = 1\n# at column 0\n    g self = 2\n",
        "  # indented, on the first line\nx = 1\n",
        "f x =\n    x\n  # the last line",
        "f x =\n    x\n  ",
    ];
    for src in sources {
        assert_eq!(lex_errs(src), Vec::<String>::new(), "{src}");
        assert!(parses(src), "{src}");
    }
    // the body goes on after the comment, and is not ended by it
    let ast =
        erg_parser::parse::SimpleParser::parse("f x =\n    y = x\n# c\n    y\nz = 1\n".into())
            .unwrap()
            .ast;
    assert_eq!(ast.len(), 2, "{ast}");
}

#[test]
fn braces_in_interpolation() {
    for src in [
        "print! \"\\{ {.a = 1}.a }\"\n",
        "print! \"\\{ {1, 2} }\"\n",
        "print! \"\\{ {1: 2}[1] }\"\n",
        "print! \"a\\{ {\"k\\{1}\": {2}} }b\\{ {=} }c\"\n",
        "print! \"\"\"a\\{ {1: {2: 3}}[1][2] }\nb\\{ {1} }\"\"\"\n",
    ] {
        assert_eq!(lex_errs(src), Vec::<String>::new(), "{src}");
        assert!(parses(src), "{src}");
    }
    // what is not closed is still reported
    for src in [
        "print! \"\\{ 1\"\n",
        "print! \"\\{ {1 }\"\n",
        "print! \"\\{ {1, 2 \"\n",
    ] {
        let errs = lex_errs(src);
        assert_eq!(errs.len(), 1, "{src}: {errs:?}");
        assert!(errs[0].contains("interpolation"), "{src}: {errs:?}");
    }
    assert!(!parses("print! \"\\{ 1\nprint! 2\n"));
    assert!(!parses("print! \"\\{ {1 }\nprint! 2\n"));
}

#[test]
fn tuple_index_of_any_expression() {
    for src in [
        "x = (1, 2).1\n",
        "x = [t][0].1\n",
        "x = (t).0\n",
        "x = (t).0.1\n",
        "x = (t).0.1.2\n",
        "x = f(t).0.1 + t.0.1\n",
        "x = {.a = t}.a.1\n",
        "x = {.a = t}.a.1.0\n",
        "x = (r).a.b\n",
    ] {
        assert!(parses(src), "{src}");
    }
    // `(r).a.b` is not `(r).a(.b)`
    let ast = erg_parser::parse::SimpleParser::parse("x = (r).a.b.0\n".into())
        .unwrap()
        .ast;
    assert!(!ast.to_string().contains("(.b"), "{ast}");
    assert!(!parses("x = 1.0.1\n"));
    assert!(!parses("x = (t).0 .1\n"));
}

/// The string goes on after an invalid escape: its closing quote does not open another.
#[test]
fn one_error_for_an_invalid_escape() {
    for src in [
        "print! \"\\a\"\n",
        "print! \"a\\qb\"\n",
        "print! \"\\xg1\"\n",
        "print! \"\"\"a\nb\\q\"\"\"\n",
        "print! \"\\{1}\\q\"\n",
    ] {
        let errs = lex_errs(src);
        assert_eq!(errs.len(), 1, "{src}: {errs:?}");
        assert!(errs[0].contains("escape"), "{src}: {errs:?}");
    }
    assert_eq!(lex_errs("print! \"\\a\" + \"\\b\"\nx = 1\n").len(), 2);
    // nothing to read after the backslash: an error, not a panic
    for src in [
        "print! \"ab\\",
        "print! \"ab\\x",
        "print! \"\"\"ab\\",
        "print! \"\\{1}\\",
    ] {
        assert!(!lex_errs(src).is_empty(), "{src}");
    }
    assert_eq!(
        lex_errs("print! \"\\x41\\{1}\\x42\"\n"),
        Vec::<String>::new()
    );
}

#[test]
fn discard_in_generator() {
    assert!(parses("x = [1 | _ <- 1..3]\n"));
    assert!(parses("x = {y | y <- 0..1; _ <- 0..1}\n"));
}

/// The attributes of a record can be on lines of their own, with no `;`.
#[test]
fn record_attrs_on_lines() {
    let src = "x = {\n    .a = \"a\"\n        .upper()\n    .b = [1,\n        2]\n    c = {\n        .d = 1\n        .e = 2\n    }\n    .f y: Int = y; .g = 1\n    .h = f 1,\n        2\n}\n";
    let ast = erg_parser::parse::SimpleParser::parse(src.into())
        .unwrap()
        .ast;
    let erg_parser::ast::Expr::Def(def) = ast.first().unwrap() else {
        panic!("{ast}")
    };
    let n_attrs = match def.body.block.first() {
        Some(erg_parser::ast::Expr::Record(erg_parser::ast::Record::Mixed(rec))) => rec.attrs.len(),
        Some(erg_parser::ast::Expr::Record(erg_parser::ast::Record::Normal(rec))) => {
            rec.attrs.len()
        }
        _ => panic!("{ast}"),
    };
    assert_eq!(n_attrs, 6, "{ast}");
    // not attributes: nothing is separated
    assert!(parses("x = {\n    1,\n    2\n}\n"));
    assert!(parses("x = {\n    \"a\": 1,\n    b: 2\n}\n"));
    assert!(parses("x = {\n    y\n        .f(z := 1)\n}\n"));
}
