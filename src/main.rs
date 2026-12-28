extern crate erg;
extern crate erg_compiler;
extern crate erg_parser;

use erg_common::config::{ErgConfig, ErgMode::*};
use erg_common::env::{EmbeddedLib, opt_which_python};
use erg_common::spawn::exec_new_thread;
use erg_common::traits::{ExitStatus, Runnable};

use erg_compiler::build_package::{PackageBuilder, PackageTypeChecker};
use erg_fmt::Formatter;
use erg_linter::Linter;
use erg_parser::ParserRunner;
use erg_parser::lex::LexerRunner;

use erg_compiler::transpile::Transpiler;
use erg_compiler::ty::deserialize::Deserializer;
use erg_compiler::{ASTBuilder, Compiler};

use erg::{DummyVM, PackageManagerRunner};

fn run() {
    let cfg = ErgConfig::parse();
    // these two generate code for the interpreter and cannot start without one
    let needs_python = match cfg.mode {
        Compile => cfg.py_magic_num.is_none() || cfg.target_version.is_none(),
        Execute => cfg.py_command.is_none(),
        _ => false,
    };
    if needs_python && let Err(err) = opt_which_python() {
        eprintln!("{err}");
        std::process::exit(1);
    }
    let stat = match cfg.mode {
        Lex => LexerRunner::run(cfg),
        Parse => ParserRunner::run(cfg),
        Desugar => ASTBuilder::run(cfg),
        TypeCheck => PackageTypeChecker::run(cfg),
        FullCheck => PackageBuilder::run(cfg),
        Compile => Compiler::run(cfg),
        Transpile => Transpiler::run(cfg),
        Execute => DummyVM::run(cfg),
        Read => Deserializer::run(cfg),
        Pack => PackageManagerRunner::run(cfg),
        Lint => Linter::run(cfg),
        Fmt => Formatter::run(cfg),
        PyDecl => {
            #[cfg(feature = "pydecl")]
            {
                erg::pydecl::run(cfg)
            }
            #[cfg(not(feature = "pydecl"))]
            {
                let _ = cfg;
                eprintln!(
                    "This version of the build does not support the pydecl subcommand (rebuild with `--features pydecl`)"
                );
                ExitStatus::ERR1
            }
        }
        LanguageServer => {
            #[cfg(feature = "els")]
            {
                use els::ErgLanguageServer;
                let server = ErgLanguageServer::new(cfg, None);
                server.run();
                ExitStatus::OK
            }
            #[cfg(not(feature = "els"))]
            {
                eprintln!("This version of the build does not support language server mode");
                ExitStatus::ERR1
            }
        }
    };
    std::process::exit(stat.code);
}

fn main() {
    // before anything resolves a path, and so before anything is compiled
    erg_common::env::set_embedded_lib(EmbeddedLib {
        id: erg::embedded_lib::ID,
        files: erg::embedded_lib::FILES,
    });
    exec_new_thread(run, "erg");
}
