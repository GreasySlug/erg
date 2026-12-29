use std::any::type_name;
use std::io;
use std::io::{BufRead, Read, stdin};
use std::ops::Not;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use erg_common::config::{ErgConfig, ErgMode};
use erg_common::consts::PYTHON_MODE;
use erg_common::dict::Dict;
use erg_common::env::erg_path;
use erg_common::pathutil::NormalizedPathBuf;
use erg_common::set::Set;
use erg_common::shared::{MappedRwLockReadGuard, Shared};
use erg_common::spawn::{safe_yield, spawn_new_thread};
use erg_common::traits::Stream;
use erg_common::vfs::VFS;
use erg_common::{fn_name, lsp_log, normalize_path};

use erg_compiler::artifact::BuildRunnable;
use erg_compiler::build_package::PackageBuilder;
use erg_compiler::context::{Context, ModuleContext};
use erg_compiler::erg_parser::ast::Module;
use erg_compiler::erg_parser::parse::{Parsable, SimpleParser};
use erg_compiler::error::CompileWarning;
use erg_compiler::hir::{Expr, HIR};
use erg_compiler::lower::ASTLowerer;
use erg_compiler::module::{IRs, ModuleEntry, SharedCompilerResource, SharedModuleCache};
use erg_compiler::ty::{HasType, Type};

pub use molc::RedirectableStdout;
use molc::{FakeClient, LangServer};

use lsp_types::error_codes::REQUEST_CANCELLED;
use lsp_types::request::{
    CallHierarchyIncomingCalls, CallHierarchyOutgoingCalls, CallHierarchyPrepare,
    CodeActionRequest, CodeActionResolveRequest, CodeLensRequest, Completion,
    DocumentHighlightRequest, DocumentLinkRequest, DocumentSymbolRequest, ExecuteCommand,
    FoldingRangeRequest, Formatting, GotoDeclaration, GotoDefinition, GotoImplementation,
    GotoTypeDefinition, HoverRequest, InlayHintRequest, InlayHintResolveRequest,
    LinkedEditingRange, MonikerRequest, OnTypeFormatting, PrepareRenameRequest, RangeFormatting,
    References, Rename, Request, ResolveCompletionItem, SelectionRangeRequest,
    SemanticTokensFullRequest, SignatureHelpRequest, WillRenameFiles, WorkspaceSymbol,
};
use lsp_types::{
    CallHierarchyServerCapability, CodeActionKind, CodeActionOptions, CodeActionProviderCapability,
    CodeLensOptions, CompletionOptions, ConfigurationItem, ConfigurationParams,
    DeclarationCapability, DidChangeConfigurationParams, DidChangeTextDocumentParams,
    DidChangeWatchedFilesParams, DidOpenTextDocumentParams, DidSaveTextDocumentParams,
    DocumentLinkOptions, DocumentOnTypeFormattingOptions, ExecuteCommandOptions, FileChangeType,
    FoldingRangeProviderCapability, HoverProviderCapability, ImplementationProviderCapability,
    InitializeParams, InitializeResult, InlayHintOptions, InlayHintServerCapabilities,
    LinkedEditingRangeServerCapabilities, NumberOrString, OneOf, Position, ProgressParams,
    ProgressParamsValue, Registration, RegistrationParams, RenameOptions,
    SelectionRangeProviderCapability, SemanticTokenModifier, SemanticTokenType,
    SemanticTokensFullOptions, SemanticTokensLegend, SemanticTokensOptions,
    SemanticTokensServerCapabilities, ServerCapabilities, SignatureHelpOptions,
    TypeDefinitionProviderCapability, WorkDoneProgress, WorkDoneProgressBegin,
    WorkDoneProgressCreateParams, WorkDoneProgressEnd, WorkDoneProgressOptions,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::json;

use crate::channels::{SendChannels, Sendable, WorkerMessage};
use crate::completion::CompletionCache;
use crate::file_cache::FileCache;
use crate::hir_visitor::{ExprKind, HIRVisitor};
use crate::message::{ErrorMessage, LSPResult};
use crate::multiplexer::ReceiverMultiplexer;
use crate::pull_diagnostic::{DocumentDiagnostic, WorkspaceDiagnostic};
use crate::scheduler::{MAX_WORKERS, Scheduler};
use crate::thread_pool::ThreadPool;
use crate::type_hierarchy::{TypeHierarchyPrepare, TypeHierarchySubtypes, TypeHierarchySupertypes};
use crate::util::{self, NormalizedUrl};

pub const HEALTH_CHECKER_ID: i64 = 10000;
pub const ASK_AUTO_SAVE_ID: i64 = 10001;
/// IDs for server-initiated LSP requests (`workspace/applyEdit`, etc.).
/// Starts well above the reserved health-check / auto-save IDs.
static NEXT_CLIENT_REQ_ID: AtomicI64 = AtomicI64::new(20000);
/// Internal ids of client requests whose id is not an integer (see
/// [`Server::intern_request_id`]). LSP integers are 32-bit, so no client
/// number is in this range.
static NEXT_INTERNED_REQ_ID: AtomicI64 = AtomicI64::new(i64::MIN);

pub type ELSResult<T> = Result<T, Box<dyn std::error::Error>>;

/// The JSON-RPC error code of a failure of the server itself.
const INTERNAL_ERROR: i64 = -32603;

/// The id of a response to a request of the server, which sends numbers only.
/// Numbers sent back as strings are accepted.
fn response_id(id: &Value) -> Option<i64> {
    id.as_i64()
        .or_else(|| id.as_str().and_then(|s| s.parse().ok()))
}

/// Checks a header line, returning the value of `Content-Length`.
fn parse_header(line: &str) -> io::Result<Option<usize>> {
    let invalid = |msg: String| io::Error::new(io::ErrorKind::InvalidData, msg);
    let Some((name, value)) = line.split_once(':') else {
        return Err(invalid(format!("Header '{line}' is malformed")));
    };
    let value = value.trim();
    match &name.to_ascii_lowercase()[..] {
        "content-length" => value
            .parse::<usize>()
            .map(Some)
            .map_err(|_| invalid("Couldn't read size".to_string())),
        "content-type" => {
            // `application/vscode-jsonrpc; charset=utf-8`, or only the charset
            // as old clients send it
            let mut params = value.split(';').map(str::trim);
            let charset = match params.next() {
                Some(media) if media.contains('/') => params.find_map(|param| {
                    let (key, value) = param.split_once('=')?;
                    key.trim()
                        .eq_ignore_ascii_case("charset")
                        .then(|| value.trim().trim_matches('"'))
                }),
                first => first,
            };
            match charset {
                Some(charset)
                    if !charset.eq_ignore_ascii_case("utf-8")
                        && !charset.eq_ignore_ascii_case("utf8") =>
                {
                    Err(invalid(format!("Content type '{value}' is invalid")))
                }
                _ => Ok(None),
            }
        }
        // Ignore unknown headers (specification doesn't say what to do in this case).
        _ => Ok(None),
    }
}

pub type ErgLanguageServer = Server<PackageBuilder>;

pub type Handler<Server, Params, Out = ()> = fn(&mut Server, Params) -> ELSResult<Out>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DefaultFeatures {
    /* LSP features */
    CodeAction,
    CodeLens,
    Completion,
    Diagnostics,
    FindReferences,
    GotoDefinition,
    GotoTypeDefinition,
    Hover,
    InlayHint,
    Rename,
    SemanticTokens,
    SignatureHelp,
    DocumentHighlight,
    DocumentLink,
    FoldingRange,
    SelectionRange,
    Formatting,
    /* ELS specific features */
    SmartCompletion,
    DeepCompletion,
}

impl DefaultFeatures {
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "codeaction" | "codeAction" | "code-action" => DefaultFeatures::CodeAction,
            "codelens" | "codeLens" | "code-lens" => DefaultFeatures::CodeLens,
            "completion" => DefaultFeatures::Completion,
            "diagnostic" | "diagnostics" => DefaultFeatures::Diagnostics,
            "hover" => DefaultFeatures::Hover,
            "semantictoken" | "semantictokens" | "semanticToken" | "semanticTokens"
            | "semantic-tokens" => DefaultFeatures::SemanticTokens,
            "rename" => DefaultFeatures::Rename,
            "inlayhint" | "inlayhints" | "inlayHint" | "inlayHints" | "inlay-hint"
            | "inlay-hints" => DefaultFeatures::InlayHint,
            "findreferences" | "findReferences" | "find-references" | "references" => {
                DefaultFeatures::FindReferences
            }
            "gotodefinition" | "gotoDefinition" | "goto-definition" => {
                DefaultFeatures::GotoDefinition
            }
            "gototypedefinition" | "gotoTypeDefinition" | "goto-type-definition" => {
                DefaultFeatures::GotoTypeDefinition
            }
            "signaturehelp" | "signatureHelp" | "signature-help" | "code-signature" => {
                DefaultFeatures::SignatureHelp
            }
            "documenthighlight" | "documentHighlight" | "document-highlight" => {
                DefaultFeatures::DocumentHighlight
            }
            "documentlink" | "documentLink" | "document-link" => DefaultFeatures::DocumentLink,
            "foldingrange" | "foldingRange" | "folding-range" => DefaultFeatures::FoldingRange,
            "selectionrange" | "selectionRange" | "selection-range" => {
                DefaultFeatures::SelectionRange
            }
            "formatting" | "format" | "fmt" => DefaultFeatures::Formatting,
            "smartcompletion" | "smartCompletion" | "smart-completion" => {
                DefaultFeatures::SmartCompletion
            }
            "deepcompletion" | "deepCompletion" | "deep-completion" => {
                DefaultFeatures::DeepCompletion
            }
            _ => return None,
        })
    }
}

impl From<&str> for DefaultFeatures {
    fn from(s: &str) -> Self {
        Self::from_name(s).unwrap_or_else(|| panic!("unknown feature: {s}"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OptionalFeatures {
    CheckOnType,
    Lint,
}

impl OptionalFeatures {
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "checkontype" | "checkOnType" | "check-on-type" => OptionalFeatures::CheckOnType,
            "lint" | "linting" => OptionalFeatures::Lint,
            _ => return None,
        })
    }
}

impl From<&str> for OptionalFeatures {
    fn from(s: &str) -> Self {
        Self::from_name(s).unwrap_or_else(|| panic!("unknown feature: {s}"))
    }
}

#[macro_export]
macro_rules! _log {
    ($self:ident, $($arg:tt)*) => {{
        let s = format!($($arg)*);
        let _ = $self.send_log(format!("{}@{}: {s}", file!(), line!()));
    }};
}

pub const TRIGGER_CHARS: [&str; 4] = [".", ":", "(", " "];

fn is_watched_source(path: &Path) -> bool {
    let name = path.to_string_lossy();
    name.ends_with(".er") || (PYTHON_MODE && name.ends_with(".py"))
}

/// Is `path` in a directory below `root` that holds no sources of the project: a hidden one
/// (`.git`, `.venv`, a worktree in `.claude`) or a cache (`target`, marked by `CACHEDIR.TAG`)?
fn is_in_ignored_dir(root: &Path, path: &Path) -> bool {
    let root = NormalizedPathBuf::from(root);
    let path = NormalizedPathBuf::from(path);
    let Some(dir) = path
        .strip_prefix(&*root)
        .ok()
        .and_then(|relative| relative.parent())
    else {
        return false;
    };
    let mut current = root.to_path_buf();
    dir.components().any(|component| {
        current.push(component);
        component.as_os_str().to_string_lossy().starts_with('.')
            || current.join("CACHEDIR.TAG").exists()
    })
}

fn string_list(obj: &Value, keys: &[&str]) -> Option<Vec<String>> {
    for key in keys {
        let Some(value) = obj.get(*key) else {
            continue;
        };
        if let Some(arr) = value.as_array() {
            return Some(
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect(),
            );
        }
        if let Some(s) = value.as_str() {
            return Some(vec![s.to_string()]);
        }
    }
    None
}

/// A flag that is set once and that threads can sleep on until then, instead of
/// polling it.
#[derive(Debug, Clone, Default)]
pub struct WaitableFlag(Arc<(Mutex<bool>, Condvar)>);

impl WaitableFlag {
    fn lock(&self) -> std::sync::MutexGuard<'_, bool> {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set(&self) {
        *self.lock() = true;
        self.0.1.notify_all();
    }

    pub fn is_set(&self) -> bool {
        *self.lock()
    }

    /// Blocks until the flag is set.
    pub fn wait(&self) {
        let mut set = self.lock();
        while !*set {
            set = self.0.1.wait(set).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Blocks until the flag is set or `timeout` passes; whether it is set.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let set = self.lock();
        if *set {
            return true;
        }
        let (set, _) = self
            .0
            .1
            .wait_timeout(set, timeout)
            .unwrap_or_else(|e| e.into_inner());
        *set
    }
}

#[derive(Debug, Clone, Default)]
pub struct Flags {
    pub(crate) client_initialized: WaitableFlag,
    pub(crate) workspace_checked: WaitableFlag,
    pub(crate) builtin_modules_loaded: WaitableFlag,
    /// Bumped on [`Server::restart`] so the health-check threads and the auto-diagnostics
    /// thread exit.
    pub(crate) generation: Arc<AtomicU64>,
}

impl Flags {
    /// Whether the builtin modules are loaded (the completion cache is complete).
    #[allow(unused)]
    pub fn builtin_modules_loaded(&self) -> bool {
        self.builtin_modules_loaded.is_set()
    }
}

/// A Language Server, which can be used any object implementing `BuildRunnable` internally by passing it as a generic parameter.
#[derive(Debug)]
pub struct Server<Checker: BuildRunnable = PackageBuilder, Parser: Parsable = SimpleParser> {
    pub(crate) cfg: ErgConfig,
    pub(crate) home: PathBuf,
    pub(crate) erg_path: PathBuf,
    pub(crate) init_params: InitializeParams,
    pub(crate) client_answers: Shared<Dict<i64, Value>>,
    /// IDs of server->client requests whose reply is actually read back;
    /// see [`Server::await_answer`].
    pub(crate) awaited_answers: Shared<Set<i64>>,
    /// The ids, as the client sent them, of the unanswered requests known by an
    /// internal id; see [`Server::intern_request_id`].
    pub(crate) interned_ids: Shared<Dict<i64, Value>>,
    pub(crate) disabled_features: Shared<Vec<DefaultFeatures>>,
    pub(crate) opt_features: Shared<Vec<OptionalFeatures>>,
    pub(crate) file_cache: FileCache,
    pub(crate) comp_cache: CompletionCache,
    pub flags: Flags,
    pub(crate) shared: SharedCompilerResource,
    /// The last version of the modules that have been checked again. A module is not in
    /// `shared` while it is being checked, which the background check does at any time:
    /// requests are answered from here in the meantime (see [`Server::get_module`]).
    pub(crate) previous: SharedModuleCache,
    /// Held during a check. Two checks of a file at once remove what the other has
    /// registered, and report variables as unused that are not, for example.
    /// To be locked by who calls [`Server::check_file`], before reading the code: otherwise
    /// the result for an old text could replace that for a new one.
    pub(crate) check_lock: Arc<Mutex<()>>,
    pub(crate) channels: Option<SendChannels>,
    pub(crate) stdout_redirect: Option<mpsc::Sender<Value>>,
    pub(crate) scheduler: Scheduler,
    /// Timestamp (ms since the UNIX epoch) at which the currently in-flight
    /// `dispatch` started, or `0` when the server is idle (no message being
    /// processed). The watchdog uses this to tell "stuck while processing a
    /// message" apart from "idle, waiting for the next message" — an idle
    /// server receives no messages, so a plain "time since last message"
    /// metric would wrongly flag it as stuck.
    pub(crate) in_flight_since: Arc<AtomicU64>,
    pub(crate) _parser: std::marker::PhantomData<fn() -> Parser>,
    pub(crate) _checker: std::marker::PhantomData<fn() -> Checker>,
}

/// The output as it is, without what [`Server::send_stdout`] does to responses.
struct Output<'a>(Option<&'a mpsc::Sender<Value>>);

impl RedirectableStdout for Output<'_> {
    fn sender(&self) -> Option<&mpsc::Sender<Value>> {
        self.0
    }
}

impl<C: BuildRunnable, P: Parsable> RedirectableStdout for Server<C, P> {
    fn sender(&self) -> Option<&mpsc::Sender<Value>> {
        self.stdout_redirect.as_ref()
    }

    /// Responses (results and errors alike) all come through here, and get back
    /// the id the client sent.
    fn send_stdout<T: ?Sized + Serialize>(&self, message: &T) -> ELSResult<()> {
        let output = Output(self.sender());
        if self.interned_ids.borrow().is_empty() {
            return output.send_stdout(message);
        }
        let mut message = serde_json::to_value(message)?;
        // a request or a notification of the server has a `method`
        if message.get("method").is_none() {
            let id = message.get("id").and_then(Value::as_i64);
            if let Some(original) = id.and_then(|id| self.interned_ids.borrow_mut().remove(&id)) {
                message["id"] = original;
            }
        }
        output.send_stdout(&message)
    }
}

impl LangServer for Server {
    fn dispatch(&mut self, msg: impl Into<Value>) -> Result<(), Box<dyn std::error::Error>> {
        self.dispatch(msg.into())
    }
}

impl Server {
    #[allow(unused)]
    pub fn bind_fake_client() -> FakeClient<Server> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let cfg = ErgConfig {
            mode: ErgMode::LanguageServer,
            ..Default::default()
        };
        FakeClient::new(Server::new(cfg, Some(sender)), receiver)
    }
}

impl<C: BuildRunnable, P: Parsable> Clone for Server<C, P> {
    fn clone(&self) -> Self {
        Self {
            cfg: self.cfg.clone(),
            home: self.home.clone(),
            erg_path: self.erg_path.clone(),
            init_params: self.init_params.clone(),
            client_answers: self.client_answers.clone(),
            awaited_answers: self.awaited_answers.clone(),
            interned_ids: self.interned_ids.clone(),
            disabled_features: self.disabled_features.clone(),
            opt_features: self.opt_features.clone(),
            file_cache: self.file_cache.clone(),
            comp_cache: self.comp_cache.clone(),
            shared: self.shared.clone(),
            previous: self.previous.clone(),
            check_lock: self.check_lock.clone(),
            channels: self.channels.clone(),
            flags: self.flags.clone(),
            stdout_redirect: self.stdout_redirect.clone(),
            scheduler: self.scheduler.clone(),
            in_flight_since: self.in_flight_since.clone(),
            _parser: std::marker::PhantomData,
            _checker: std::marker::PhantomData,
        }
    }
}

impl<Checker: BuildRunnable, Parser: Parsable> Server<Checker, Parser> {
    pub fn new(cfg: ErgConfig, stdout_redirect: Option<mpsc::Sender<Value>>) -> Self {
        let default_hook = panic::take_hook();
        panic::set_hook(Box::new(move |panic_info| {
            lsp_log!("{panic_info}");
            default_hook(panic_info);
        }));

        let flags = Flags::default();
        let cfg = Self::register_packages(cfg);
        let shared = SharedCompilerResource::new(cfg.copy());
        let mut args = cfg.runtime_args.iter();
        let mut disabled_features = vec![];
        let mut opt_features = vec![];
        while let Some(&arg) = args.next() {
            if arg == "--disable" {
                if let Some(&feature) = args.next() {
                    disabled_features.push(DefaultFeatures::from(feature));
                }
            } else if arg == "--enable"
                && let Some(&feature) = args.next()
            {
                opt_features.push(OptionalFeatures::from(feature));
            }
        }
        let external_items = !disabled_features.contains(&DefaultFeatures::DeepCompletion);
        Self {
            comp_cache: CompletionCache::new(
                cfg.copy(),
                flags.clone(),
                shared.clone(),
                external_items,
            ),
            shared,
            previous: SharedModuleCache::new(),
            check_lock: Arc::new(Mutex::new(())),
            cfg,
            home: normalize_path(std::env::current_dir().unwrap_or_default()),
            erg_path: erg_path().clone(), // already normalized
            init_params: InitializeParams::default(),
            client_answers: Shared::new(Dict::new()),
            awaited_answers: Shared::new(Set::new()),
            interned_ids: Shared::new(Dict::new()),
            disabled_features: Shared::new(disabled_features),
            opt_features: Shared::new(opt_features),
            file_cache: FileCache::new(stdout_redirect.clone()),
            channels: None,
            flags,
            stdout_redirect,
            scheduler: Scheduler::new(),
            in_flight_since: Arc::new(AtomicU64::new(0)),
            _parser: std::marker::PhantomData,
            _checker: std::marker::PhantomData,
        }
    }

    pub(crate) fn now_millis() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    fn register_packages(mut cfg: ErgConfig) -> ErgConfig {
        use erg_compiler::erg_parser::ast;
        let home = normalize_path(std::env::current_dir().unwrap_or_default());
        let Ok(src) = VFS.read(home.join("package.lock.er")) else {
            lsp_log!("package.lock.er not found");
            return cfg;
        };
        let Ok(artifact) = <erg_compiler::erg_parser::Parser as Parsable>::parse(src) else {
            lsp_log!("failed to parse package.lock.er");
            return cfg;
        };
        let Some(pkgs) = artifact.ast.get_attr("packages") else {
            lsp_log!("failed to get packages: {}", artifact.ast);
            return cfg;
        };
        let Some(ast::Expr::List(ast::List::Normal(lis))) = pkgs.body.block.first() else {
            lsp_log!("packages must be an array: {pkgs}");
            return cfg;
        };
        let mut packages = vec![];
        for rec in lis.iter() {
            let ast::Expr::Record(rec) = rec else {
                lsp_log!("packages must be records: {rec}");
                break;
            };
            let Some(ast::Expr::Literal(name)) =
                rec.get("name").and_then(|name| name.body.block.first())
            else {
                break;
            };
            let name = name.token.content.replace('\"', "");
            let Some(ast::Expr::Literal(as_name)) = rec
                .get("as_name")
                .and_then(|as_name| as_name.body.block.first())
            else {
                break;
            };
            let as_name = as_name.token.content.replace('\"', "");
            let Some(ast::Expr::Literal(version)) = rec
                .get("version")
                .and_then(|version| version.body.block.first())
            else {
                break;
            };
            let version = version.token.content.replace('\"', "");
            let path = rec.get("path").and_then(|path| {
                if let Some(ast::Expr::Literal(lit)) = path.body.block.first() {
                    Some(lit.token.content.replace('\"', ""))
                } else {
                    None
                }
            });
            let package = erg_common::config::Package::new(
                name.leak(),
                as_name.leak(),
                version.leak(),
                path.map(|p| &*p.leak()),
            );
            packages.push(package);
        }
        cfg.packages = Arc::from(packages);
        cfg
    }

    pub fn run(mut self) {
        let mut _self = self.clone();
        let mut handle = spawn_new_thread(
            move || loop {
                let msg = match _self.read_message() {
                    Ok(msg) => msg,
                    Err(err) => {
                        lsp_log!("error: {err}");
                        if err.kind() == io::ErrorKind::UnexpectedEof {
                            // stdin reached EOF: the client disconnected. Exit cleanly
                            // instead of panicking — panicking only kills this thread,
                            // and the crash-recovery loop would then respawn it to hit
                            // EOF again immediately, spinning in an unbounded restart storm.
                            lsp_log!("client disconnected (EOF); shutting down");
                            std::process::exit(0);
                        }
                        continue;
                    }
                };
                if let Err(err) = _self.dispatch(msg) {
                    lsp_log!("error: {err}");
                    if err.to_string().contains("sending on a closed channel") {
                        _self
                            .send_error_info("An error occurred. Restarting...")
                            .unwrap();
                        _self.restart();
                    };
                }
            },
            fn_name!(),
        );
        loop {
            // recover from crash
            if handle.is_finished() {
                let _ = self.send_error_info("The compiler has crashed. Restarting...");
                self.restart();
                let mut _self = self.clone();
                handle = spawn_new_thread(
                    move || loop {
                        let msg = match _self.read_message() {
                            Ok(msg) => msg,
                            Err(err) => {
                                lsp_log!("error: {err}");
                                if err.kind() == io::ErrorKind::UnexpectedEof {
                                    // client disconnected: exit cleanly (see above).
                                    lsp_log!("client disconnected (EOF); shutting down");
                                    std::process::exit(0);
                                }
                                continue;
                            }
                        };
                        if let Err(err) = _self.dispatch(msg) {
                            lsp_log!("error: {err}");
                            if err.to_string().contains("sending on a closed channel") {
                                _self
                                    .send_error_info("An error occurred again. Restarting...")
                                    .unwrap();
                                _self.restart();
                            };
                        }
                    },
                    fn_name!(),
                );
            }
            safe_yield();
        }
        // Ok(())
    }

    pub const fn mode(&self) -> &str {
        if PYTHON_MODE { "pylyzer" } else { "erg" }
    }

    fn read_line(&self) -> io::Result<String> {
        let mut line = String::new();
        stdin().lock().read_line(&mut line)?;
        Ok(line)
    }

    fn read_exact(&self, len: usize) -> io::Result<Vec<u8>> {
        let mut buf = vec![0; len];
        stdin().lock().read_exact(&mut buf)?;
        Ok(buf)
    }

    #[allow(clippy::field_reassign_with_default)]
    fn init(&mut self, msg: &Value, id: i64) -> ELSResult<()> {
        self.send_log("initializing ELS")?;
        if msg.get("params").is_some() && msg["params"].get("capabilities").is_some() {
            self.init_params = InitializeParams::deserialize(&msg["params"])?;
            // self.send_log(format!("set client capabilities: {:?}", self.client_capas))?;
        }
        let mut result = serde_json::to_value(InitializeResult {
            capabilities: self.init_capabilities(),
            ..Default::default()
        })?;
        // lsp-types 0.93 has no `typeHierarchyProvider` / `diagnosticProvider`;
        // advertise them by hand.
        if let Some(caps) = result.get_mut("capabilities") {
            caps["typeHierarchyProvider"] = json!(true);
            caps["diagnosticProvider"] = json!({
                "interFileDependencies": true,
                "workspaceDiagnostics": true,
            });
        }
        self.init_services();
        self.send_stdout(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        }))
    }

    #[allow(clippy::field_reassign_with_default)]
    fn init_capabilities(&mut self) -> ServerCapabilities {
        let mut capabilities = ServerCapabilities::default();
        self.file_cache.set_capabilities(&mut capabilities);
        let mut comp_options = CompletionOptions::default();
        comp_options.trigger_characters = Some(TRIGGER_CHARS.map(String::from).to_vec());
        comp_options.resolve_provider = Some(true);
        capabilities.completion_provider = if self
            .disabled_features
            .borrow()
            .contains(&DefaultFeatures::Completion)
        {
            None
        } else {
            Some(comp_options)
        };
        capabilities.rename_provider = Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: WorkDoneProgressOptions::default(),
        }));
        capabilities.references_provider = Some(OneOf::Left(true));
        capabilities.definition_provider = Some(OneOf::Left(true));
        capabilities.declaration_provider = Some(DeclarationCapability::Simple(true));
        capabilities.type_definition_provider =
            Some(TypeDefinitionProviderCapability::Simple(true));
        capabilities.implementation_provider = Some(ImplementationProviderCapability::Simple(true));
        capabilities.hover_provider = self
            .disabled_features
            .borrow()
            .contains(&DefaultFeatures::Hover)
            .not()
            .then_some(HoverProviderCapability::Simple(true));
        capabilities.inlay_hint_provider = self
            .disabled_features
            .borrow()
            .contains(&DefaultFeatures::InlayHint)
            .not()
            .then_some(OneOf::Right(InlayHintServerCapabilities::Options(
                InlayHintOptions {
                    resolve_provider: Some(true),
                    ..Default::default()
                },
            )));
        let mut sema_options = SemanticTokensOptions::default();
        sema_options.range = Some(false);
        sema_options.full = Some(SemanticTokensFullOptions::Bool(true));
        sema_options.legend = SemanticTokensLegend {
            token_types: vec![
                SemanticTokenType::NAMESPACE,
                SemanticTokenType::TYPE,
                SemanticTokenType::CLASS,
                SemanticTokenType::INTERFACE,
                SemanticTokenType::TYPE_PARAMETER,
                SemanticTokenType::PARAMETER,
                SemanticTokenType::VARIABLE,
                SemanticTokenType::PROPERTY,
                SemanticTokenType::FUNCTION,
                SemanticTokenType::METHOD,
                SemanticTokenType::STRING,
                SemanticTokenType::NUMBER,
                SemanticTokenType::OPERATOR,
            ],
            token_modifiers: vec![
                SemanticTokenModifier::DECLARATION,
                SemanticTokenModifier::DEFINITION,
                SemanticTokenModifier::READONLY,
                SemanticTokenModifier::STATIC,
                SemanticTokenModifier::DEPRECATED,
                SemanticTokenModifier::ABSTRACT,
                SemanticTokenModifier::ASYNC,
                SemanticTokenModifier::MODIFICATION,
                SemanticTokenModifier::DOCUMENTATION,
                SemanticTokenModifier::DEFAULT_LIBRARY,
            ],
        };
        capabilities.semantic_tokens_provider = self
            .disabled_features
            .borrow()
            .contains(&DefaultFeatures::SemanticTokens)
            .not()
            .then_some(SemanticTokensServerCapabilities::SemanticTokensOptions(
                sema_options,
            ));
        capabilities.code_action_provider = if self
            .disabled_features
            .borrow()
            .contains(&DefaultFeatures::CodeAction)
        {
            None
        } else {
            let options = CodeActionProviderCapability::Options(CodeActionOptions {
                code_action_kinds: Some(vec![CodeActionKind::QUICKFIX, CodeActionKind::REFACTOR]),
                resolve_provider: Some(true),
                work_done_progress_options: WorkDoneProgressOptions::default(),
            });
            Some(options)
        };
        capabilities.execute_command_provider = Some(ExecuteCommandOptions {
            commands: vec![
                format!("{}.eliminate_unused_vars", self.mode()),
                format!("{}.forceShutdown", self.mode()),
                format!("{}.restartServer", self.mode()),
            ],
            work_done_progress_options: WorkDoneProgressOptions::default(),
        });
        capabilities.signature_help_provider = self
            .disabled_features
            .borrow()
            .contains(&DefaultFeatures::SignatureHelp)
            .not()
            .then_some(SignatureHelpOptions {
                trigger_characters: Some(vec!["(".to_string(), ",".to_string(), "|".to_string()]),
                retrigger_characters: None,
                work_done_progress_options: WorkDoneProgressOptions {
                    work_done_progress: None,
                },
            });
        capabilities.code_lens_provider = if self
            .disabled_features
            .borrow()
            .contains(&DefaultFeatures::CodeLens)
        {
            None
        } else {
            Some(CodeLensOptions {
                resolve_provider: Some(false),
            })
        };
        capabilities.workspace_symbol_provider = Some(OneOf::Left(true));
        capabilities.document_symbol_provider = Some(OneOf::Left(true));
        capabilities.document_link_provider = if self
            .disabled_features
            .borrow()
            .contains(&DefaultFeatures::DocumentLink)
        {
            None
        } else {
            Some(DocumentLinkOptions {
                resolve_provider: Some(false),
                work_done_progress_options: Default::default(),
            })
        };
        capabilities.call_hierarchy_provider = Some(CallHierarchyServerCapability::Simple(true));
        capabilities.folding_range_provider = Some(FoldingRangeProviderCapability::Simple(
            self.disabled_features
                .borrow()
                .contains(&DefaultFeatures::FoldingRange)
                .not(),
        ));
        capabilities.selection_range_provider =
            Some(SelectionRangeProviderCapability::Simple(true));
        capabilities.document_highlight_provider = Some(OneOf::Left(
            self.disabled_features
                .borrow()
                .contains(&DefaultFeatures::DocumentHighlight)
                .not(),
        ));
        let formatting = self
            .disabled_features
            .borrow()
            .contains(&DefaultFeatures::Formatting)
            .not();
        capabilities.document_formatting_provider = Some(OneOf::Left(formatting));
        capabilities.document_range_formatting_provider = Some(OneOf::Left(formatting));
        capabilities.document_on_type_formatting_provider =
            formatting.then_some(DocumentOnTypeFormattingOptions {
                first_trigger_character: "\n".to_string(),
                more_trigger_character: Some(vec!["}".to_string()]),
            });
        capabilities.linked_editing_range_provider =
            Some(LinkedEditingRangeServerCapabilities::Simple(true));
        capabilities.moniker_provider = Some(OneOf::Left(true));
        capabilities
    }

    /// Declares that the reply to the server->client request `id` will be read
    /// back out of `client_answers`.
    ///
    /// Replies to anything not declared here are dropped. Most server->client
    /// requests (`workspace/applyEdit`, `client/registerCapability`) are
    /// fire-and-forget, and keeping their replies would leave an entry in
    /// `client_answers` for the rest of the session.
    fn await_answer(&self, id: i64) {
        self.awaited_answers.borrow_mut().insert(id);
    }

    pub(crate) fn ask_auto_save(&self) -> ELSResult<()> {
        self.await_answer(ASK_AUTO_SAVE_ID);
        let params = ConfigurationParams {
            items: vec![ConfigurationItem {
                scope_uri: None,
                section: Some("files.autoSave".to_string()),
            }],
        };
        self.send_stdout(&json!({
            "jsonrpc": "2.0",
            "id": ASK_AUTO_SAVE_ID,
            "method": "workspace/configuration",
            "params": params,
        }))
    }

    fn send_request_cancelled(&self, id: i64) -> ELSResult<()> {
        self.send_stdout(&ErrorMessage::new(
            Some(id),
            json!({
                "code": REQUEST_CANCELLED,
                "message": "Request cancelled",
            }),
        ))
    }

    /// Send a request from the server to the client (e.g. `workspace/applyEdit`).
    pub(crate) fn send_client_request<P: Serialize>(
        &self,
        method: &str,
        params: P,
    ) -> ELSResult<i64> {
        let id = NEXT_CLIENT_REQ_ID.fetch_add(1, Ordering::Relaxed);
        self.send_stdout(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))?;
        Ok(id)
    }

    fn register_watched_files(&self) -> ELSResult<()> {
        let dynamic = self
            .init_params
            .capabilities
            .workspace
            .as_ref()
            .and_then(|w| w.did_change_watched_files.as_ref())
            .and_then(|c| c.dynamic_registration)
            .unwrap_or(false);
        if !dynamic {
            return Ok(());
        }
        let glob = if PYTHON_MODE {
            "**/*.{er,py}"
        } else {
            "**/*.er"
        };
        let params = RegistrationParams {
            registrations: vec![Registration {
                id: "els/didChangeWatchedFiles".to_string(),
                method: "workspace/didChangeWatchedFiles".to_string(),
                register_options: Some(json!({
                    "watchers": [{ "globPattern": glob }]
                })),
            }],
        };
        self.send_client_request("client/registerCapability", params)?;
        Ok(())
    }

    fn apply_client_settings(&mut self, settings: &Value) {
        let els = settings
            .get("els")
            .or_else(|| settings.get("erg").and_then(|e| e.get("els")))
            .or_else(|| settings.get("erg"))
            .unwrap_or(settings);
        if let Some(disable) = string_list(els, &["disable", "disabledFeatures"]) {
            *self.disabled_features.borrow_mut() = disable
                .iter()
                .filter_map(|s| DefaultFeatures::from_name(s))
                .collect();
        }
        if let Some(enable) = string_list(els, &["enable", "enabledFeatures"]) {
            *self.opt_features.borrow_mut() = enable
                .iter()
                .filter_map(|s| OptionalFeatures::from_name(s))
                .collect();
        }
        if let Some(n) = els.get("indent").and_then(|v| v.as_u64()) {
            self.cfg.fmt.indent = (n as usize).max(1);
        }
    }

    fn handle_did_change_watched_files(
        &mut self,
        params: DidChangeWatchedFilesParams,
    ) -> ELSResult<()> {
        for event in params.changes {
            let uri = NormalizedUrl::new(event.uri);
            let Ok(path) = uri.to_file_path() else {
                continue;
            };
            if !is_watched_source(&path) {
                continue;
            }
            if self.file_cache.editing.borrow().contains(&uri) {
                continue;
            }
            if event.typ == FileChangeType::DELETED {
                let dependents = self.dependents_of(&uri);
                if !self.file_cache.is_open(&uri) {
                    self.file_cache.remove(&uri);
                }
                let path = NormalizedPathBuf::from(path);
                self.shared.clear_path(&path);
                self.previous.remove(&path);
                let mut gone = Set::new();
                gone.insert(uri.clone());
                self.send_empty_diagnostics(gone)?;
                for dep in dependents {
                    if let Ok(code) = self.file_cache.get_entire_code(&dep) {
                        self.recheck_file(dep, code)?;
                    }
                }
            } else if event.typ == FileChangeType::CREATED || event.typ == FileChangeType::CHANGED {
                if self.file_cache.is_open(&uri) {
                    continue;
                }
                // Checking whatever appears there means checking whole worktrees and
                // the temporary files of tests, unless a module in use imports it.
                if is_in_ignored_dir(&self.home, &path) && self.dependents_of(&uri).is_empty() {
                    continue;
                }
                let code = match self.file_cache.reload_from_disk(&uri) {
                    Ok(code) => code,
                    Err(err) => {
                        _log!(self, "watched file unreadable: {uri}: {err}");
                        continue;
                    }
                };
                self.recheck_file(uri, code)?;
            }
        }
        Ok(())
    }

    fn start_language_services(&mut self) {
        let (senders, receivers) = SendChannels::new();
        self.channels = Some(senders);
        let mut mux = ReceiverMultiplexer::new(receivers.wake);
        mux.add::<Completion>(receivers.completion, Self::handle_completion);
        mux.add::<ResolveCompletionItem>(
            receivers.resolve_completion,
            Self::handle_resolve_completion,
        );
        mux.add::<GotoDefinition>(receivers.goto_definition, Self::handle_goto_definition);
        mux.add::<GotoDeclaration>(receivers.goto_declaration, Self::handle_goto_declaration);
        mux.add::<GotoTypeDefinition>(
            receivers.goto_type_definition,
            Self::handle_goto_type_definition,
        );
        mux.add::<GotoImplementation>(
            receivers.goto_implementation,
            Self::handle_goto_implementation,
        );
        mux.add::<SemanticTokensFullRequest>(
            receivers.semantic_tokens_full,
            Self::handle_semantic_tokens_full,
        );
        mux.add::<InlayHintRequest>(receivers.inlay_hint, Self::handle_inlay_hint);
        mux.add::<InlayHintResolveRequest>(
            receivers.inlay_hint_resolve,
            Self::handle_inlay_hint_resolve,
        );
        mux.add::<HoverRequest>(receivers.hover, Self::handle_hover);
        mux.add::<References>(receivers.references, Self::handle_references);
        mux.add::<CodeLensRequest>(receivers.code_lens, Self::handle_code_lens);
        mux.add::<CodeActionRequest>(receivers.code_action, Self::handle_code_action);
        mux.add::<CodeActionResolveRequest>(
            receivers.code_action_resolve,
            Self::handle_code_action_resolve,
        );
        mux.add::<SignatureHelpRequest>(receivers.signature_help, Self::handle_signature_help);
        mux.add::<WillRenameFiles>(receivers.will_rename_files, Self::handle_will_rename_files);
        mux.add::<ExecuteCommand>(receivers.execute_command, Self::handle_execute_command);
        mux.add::<WorkspaceSymbol>(receivers.workspace_symbol, Self::handle_workspace_symbol);
        mux.add::<DocumentSymbolRequest>(receivers.document_symbol, Self::handle_document_symbol);
        mux.add::<CallHierarchyPrepare>(
            receivers.call_hierarchy_prepare,
            Self::handle_call_hierarchy_prepare,
        );
        mux.add::<CallHierarchyIncomingCalls>(
            receivers.call_hierarchy_incoming,
            Self::handle_call_hierarchy_incoming,
        );
        mux.add::<CallHierarchyOutgoingCalls>(
            receivers.call_hierarchy_outgoing,
            Self::handle_call_hierarchy_outgoing,
        );
        mux.add::<TypeHierarchyPrepare>(
            receivers.type_hierarchy_prepare,
            Self::handle_type_hierarchy_prepare,
        );
        mux.add::<TypeHierarchySupertypes>(
            receivers.type_hierarchy_supertypes,
            Self::handle_type_hierarchy_supertypes,
        );
        mux.add::<TypeHierarchySubtypes>(
            receivers.type_hierarchy_subtypes,
            Self::handle_type_hierarchy_subtypes,
        );
        mux.add::<FoldingRangeRequest>(receivers.folding_range, Self::handle_folding_range);
        mux.add::<SelectionRangeRequest>(receivers.selection_range, Self::handle_selection_range);
        mux.add::<DocumentHighlightRequest>(
            receivers.document_highlight,
            Self::handle_document_highlight,
        );
        mux.add::<DocumentLinkRequest>(receivers.document_link, Self::handle_document_link);
        mux.add::<Formatting>(receivers.formatting, Self::handle_formatting);
        mux.add::<RangeFormatting>(receivers.range_formatting, Self::handle_range_formatting);
        mux.add::<OnTypeFormatting>(
            receivers.on_type_formatting,
            Self::handle_on_type_formatting,
        );
        mux.add::<LinkedEditingRange>(
            receivers.linked_editing_range,
            Self::handle_linked_editing_range,
        );
        mux.add::<MonikerRequest>(receivers.moniker, Self::handle_moniker);
        mux.add::<DocumentDiagnostic>(
            receivers.document_diagnostic,
            Self::handle_document_diagnostic,
        );
        mux.add::<WorkspaceDiagnostic>(
            receivers.workspace_diagnostic,
            Self::handle_workspace_diagnostic,
        );
        self.start_client_health_checker(receivers.health_check);
        self.start_worker_pool(mux);
    }

    /// Runs the request handlers on a pool of [`MAX_WORKERS`] threads fed by one
    /// dispatcher, which owns the request channels' receivers. Closing the
    /// channels ([`SendChannels::close`], or their being dropped by
    /// [`Self::restart`]) ends the dispatcher, which lets the pool finish what is
    /// queued and exit.
    fn start_worker_pool(&self, mut mux: ReceiverMultiplexer<Checker, Parser>) {
        let pool = ThreadPool::new(MAX_WORKERS, "els_worker", || self.clone());
        spawn_new_thread(
            move || {
                let mut jobs = Vec::new();
                loop {
                    let received = mux.recv_jobs(&mut jobs);
                    for job in jobs.drain(..) {
                        let _ = pool.submit(job);
                    }
                    if received.is_err() {
                        pool.close();
                        break;
                    }
                }
            },
            "els_dispatcher",
        );
    }

    fn init_services(&mut self) {
        self.start_language_services();
        self.start_workspace_diagnostics();
        self.start_auto_diagnostics();
        self.start_watchdog();
    }

    fn exit(&self) -> ELSResult<()> {
        self.send_log("exiting ELS")?;
        std::process::exit(0);
    }

    fn shutdown(&self, id: i64) -> ELSResult<()> {
        self.send_log("shutting down ELS")?;
        self.send_stdout(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": json!(null),
        }))
    }

    /// Restart the server. Clear caches and close & reopen channels.
    /// The server does not erase client-dependent information because it cannot notify the client of the restart and receive resources (such as workspace files) again.
    pub fn restart(&mut self) {
        lsp_log!("restarting ELS");
        // A dispatch that panicked (unwind) leaves `in_flight_since` set; clear it
        // on recovery so the watchdog does not flag the restarted server as stuck.
        self.in_flight_since.store(0, Ordering::Relaxed);
        self.flags.generation.fetch_add(1, Ordering::Relaxed);
        // Not `clear()`: the process survives a restart, so the client will not
        // re-send `didOpen` and cleared entries would never come back. Re-reading
        // instead drops whatever the dead message loop left half-applied --
        // keeping it means every later `didChange` splices the client's
        // coordinates into a buffer the client never had, and completions built
        // from that text (`magic_completion_items` pastes the receiver's source
        // verbatim) paste the stale text back into the document.
        self.file_cache.resync_from_disk();
        if let Some(chan) = self.channels.as_ref() {
            chan.close();
        }
        // Not `clear_all()`: other threads may be in the middle of a check (the standard
        // library is loaded in one that takes seconds), and with the module graph and the
        // promises gone they would panic or wait forever. They finish with the old ones.
        self.shared = SharedCompilerResource::new(self.cfg.copy());
        self.previous = SharedModuleCache::new();
        // a check that does not end may be the reason for the restart
        self.check_lock = Arc::new(Mutex::new(()));
        self.flags.builtin_modules_loaded = WaitableFlag::default();
        self.comp_cache = CompletionCache::new(
            self.cfg.copy(),
            self.flags.clone(),
            self.shared.clone(),
            !self
                .disabled_features
                .borrow()
                .contains(&DefaultFeatures::DeepCompletion),
        );
        self.start_language_services();
        self.start_workspace_diagnostics();
        self.start_auto_diagnostics();
    }

    /// Copied and modified from RLS, https://github.com/rust-lang/rls/blob/master/rls/src/server/io.rs
    fn read_message(&self) -> Result<Value, io::Error> {
        // Read in the "Content-Length: xx" part.
        let mut size: Option<usize> = None;
        loop {
            let buffer = self.read_line()?;

            // End of input.
            if buffer.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "EOF encountered in the middle of reading LSP headers",
                ));
            }

            // Header section is finished, break from the loop.
            if buffer == "\r\n" {
                break;
            }

            if let Some(length) = parse_header(&buffer)? {
                size = Some(length);
            }
        }
        let size = match size {
            Some(size) => size,
            None => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Message is missing 'content-length' header",
                ));
            }
        };

        let content = self.read_exact(size)?;

        let s = String::from_utf8(content)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(Value::from_str(&s)?)
    }

    pub fn dispatch(&mut self, msg: Value) -> ELSResult<()> {
        // Mark a message as in-flight while it is being handled. The watchdog
        // only treats the server as stuck when a dispatch stays in-flight past
        // its timeout; clearing this back to 0 on return keeps an idle server
        // (one that is simply waiting for the next message) from being killed.
        self.in_flight_since
            .store(Self::now_millis(), Ordering::Relaxed);
        let res = self.dispatch_inner(msg);
        self.in_flight_since.store(0, Ordering::Relaxed);
        res
    }

    fn dispatch_inner(&mut self, msg: Value) -> ELSResult<()> {
        let id = msg.get("id").filter(|id| !id.is_null());
        match (id, msg.get("method").and_then(|m| m.as_str())) {
            (Some(id), Some(method)) => {
                let id = self.intern_request_id(id);
                self.handle_request(&msg, id, method)
            }
            (Some(id), None) => match response_id(id) {
                Some(id) => self.handle_response(id, &msg),
                None => self.send_invalid_req_error(),
            },
            (None, Some(notification)) => self.handle_notification(&msg, notification),
            _ => self.send_invalid_req_error(),
        }
    }

    /// The number a request is known by inside the server. An integer id is
    /// itself. Any other (a string, even `"77"`) gets a number of its own, and
    /// is kept until the request is answered.
    fn intern_request_id(&self, id: &Value) -> i64 {
        id.as_i64().unwrap_or_else(|| {
            let internal = NEXT_INTERNED_REQ_ID.fetch_add(1, Ordering::Relaxed);
            self.interned_ids.borrow_mut().insert(internal, id.clone());
            internal
        })
    }

    /// The numbers of the requests a `$/cancelRequest` of `id` is about.
    fn internal_ids(&self, id: &Value) -> Vec<i64> {
        if let Some(id) = id.as_i64() {
            return vec![id];
        }
        // none if it has been answered
        self.interned_ids
            .borrow()
            .iter()
            .filter(|(_, original)| *original == id)
            .map(|(internal, _)| *internal)
            .collect()
    }

    fn parse_send<R>(&self, id: i64, msg: &Value) -> ELSResult<()>
    where
        R: lsp_types::request::Request + 'static,
        R::Result: Serialize,
        Server<Checker, Parser>: Sendable<R>,
    {
        let params = R::Params::deserialize(&msg["params"])?;
        self.send(id, params)?;
        Ok(())
    }

    /// Executes one request of type `R` on this worker: admits it through the
    /// scheduler, runs `handler` unless it was cancelled, and answers the client
    /// with the result, the error, or `-32800` for a cancellation.
    pub(crate) fn execute_request<R>(
        &mut self,
        id: i64,
        params: R::Params,
        handler: Handler<Server<Checker, Parser>, R::Params, R::Result>,
    ) where
        R: lsp_types::request::Request + 'static,
        R::Result: Serialize,
    {
        self.scheduler.register(id, R::METHOD);
        if self.scheduler.acquire(id).is_none() {
            _log!(self, "canceled: {id}");
            let _ = self.send_request_cancelled(id);
            // acquire never ran, so FinishGuard was not created.
            // Still drop the cancelled mark or a later request
            // reusing this id is treated as already cancelled.
            let _ = self.scheduler.finish(id);
            return;
        }
        // Drops at the end of this function, removing the task from the
        // executing set even if `handler` panics and unwinds.
        let _finish = self.scheduler.finish_on_drop(id);
        if self.scheduler.is_cancelled(id) {
            _log!(self, "canceled (executing): {id}");
            let _ = self.send_request_cancelled(id);
            return;
        }
        // A panic must not leave the client waiting for the answer.
        let result = panic::catch_unwind(AssertUnwindSafe(|| handler(self, params)));
        let Ok(result) = result else {
            let _ = self.send_stdout(&ErrorMessage::new(
                Some(id),
                json!({
                    "code": INTERNAL_ERROR,
                    "message": format!("{} panicked", R::METHOD),
                }),
            ));
            return;
        };
        match result {
            Ok(result) => {
                if self.scheduler.is_cancelled(id) {
                    _log!(self, "canceled after handler: {id}");
                    let _ = self.send_request_cancelled(id);
                } else {
                    let _ = self.send_stdout(&LSPResult::new(id, result));
                }
            }
            Err(err) => {
                lsp_log!("error: {err}");
                let _ = self.send_stdout(&ErrorMessage::new(
                    Some(id),
                    format!("err from {}: {err}", type_name::<R>()).into(),
                ));
            }
        }
    }

    fn start_work_done_progress(&self, title: &str) -> NumberOrString {
        let token = NumberOrString::String(title.to_string());
        let progress_token = WorkDoneProgressCreateParams {
            token: token.clone(),
        };
        let _ = self.send_stdout(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "window/workDoneProgress/create",
            "params": progress_token,
        }));
        let progress_begin = WorkDoneProgressBegin {
            title: title.to_string(),
            cancellable: Some(false),
            message: None,
            percentage: Some(0),
        };
        let params = ProgressParams {
            token: token.clone(),
            value: ProgressParamsValue::WorkDone(WorkDoneProgress::Begin(progress_begin)),
        };
        let _ = self.send_stdout(&json!({
            "jsonrpc": "2.0",
            "method": "$/progress",
            "params": params,
        }));
        token
    }

    fn stop_work_done_progress(&self, token: NumberOrString, message: &str) {
        let progress_end = WorkDoneProgressEnd {
            message: Some(message.to_string()),
        };
        let params = ProgressParams {
            token,
            value: ProgressParamsValue::WorkDone(WorkDoneProgress::End(progress_end)),
        };
        let _ = self.send_stdout(&json!({
            "jsonrpc": "2.0",
            "method": "$/progress",
            "params": params,
        }));
    }

    fn handle_request(&mut self, msg: &Value, id: i64, method: &str) -> ELSResult<()> {
        match method {
            "initialize" => self.init(msg, id),
            "shutdown" => self.shutdown(id),
            Rename::METHOD => self.rename(msg, id),
            PrepareRenameRequest::METHOD => self.prepare_rename(msg, id),
            Completion::METHOD => self.parse_send::<Completion>(id, msg),
            ResolveCompletionItem::METHOD => self.parse_send::<ResolveCompletionItem>(id, msg),
            GotoDefinition::METHOD => self.parse_send::<GotoDefinition>(id, msg),
            GotoDeclaration::METHOD => self.parse_send::<GotoDeclaration>(id, msg),
            GotoTypeDefinition::METHOD => self.parse_send::<GotoTypeDefinition>(id, msg),
            GotoImplementation::METHOD => self.parse_send::<GotoImplementation>(id, msg),
            HoverRequest::METHOD => self.parse_send::<HoverRequest>(id, msg),
            References::METHOD => self.parse_send::<References>(id, msg),
            SemanticTokensFullRequest::METHOD => {
                self.parse_send::<SemanticTokensFullRequest>(id, msg)
            }
            InlayHintRequest::METHOD => self.parse_send::<InlayHintRequest>(id, msg),
            InlayHintResolveRequest::METHOD => self.parse_send::<InlayHintResolveRequest>(id, msg),
            CodeActionRequest::METHOD => self.parse_send::<CodeActionRequest>(id, msg),
            CodeActionResolveRequest::METHOD => {
                self.parse_send::<CodeActionResolveRequest>(id, msg)
            }
            SignatureHelpRequest::METHOD => self.parse_send::<SignatureHelpRequest>(id, msg),
            CodeLensRequest::METHOD => self.parse_send::<CodeLensRequest>(id, msg),
            WillRenameFiles::METHOD => self.parse_send::<WillRenameFiles>(id, msg),
            ExecuteCommand::METHOD => self.parse_send::<ExecuteCommand>(id, msg),
            WorkspaceSymbol::METHOD => self.parse_send::<WorkspaceSymbol>(id, msg),
            DocumentSymbolRequest::METHOD => self.parse_send::<DocumentSymbolRequest>(id, msg),
            CallHierarchyIncomingCalls::METHOD => {
                self.parse_send::<CallHierarchyIncomingCalls>(id, msg)
            }
            CallHierarchyOutgoingCalls::METHOD => {
                self.parse_send::<CallHierarchyOutgoingCalls>(id, msg)
            }
            CallHierarchyPrepare::METHOD => self.parse_send::<CallHierarchyPrepare>(id, msg),
            TypeHierarchyPrepare::METHOD => self.parse_send::<TypeHierarchyPrepare>(id, msg),
            TypeHierarchySupertypes::METHOD => self.parse_send::<TypeHierarchySupertypes>(id, msg),
            TypeHierarchySubtypes::METHOD => self.parse_send::<TypeHierarchySubtypes>(id, msg),
            FoldingRangeRequest::METHOD => self.parse_send::<FoldingRangeRequest>(id, msg),
            SelectionRangeRequest::METHOD => self.parse_send::<SelectionRangeRequest>(id, msg),
            DocumentHighlightRequest::METHOD => {
                self.parse_send::<DocumentHighlightRequest>(id, msg)
            }
            DocumentLinkRequest::METHOD => self.parse_send::<DocumentLinkRequest>(id, msg),
            Formatting::METHOD => self.parse_send::<Formatting>(id, msg),
            RangeFormatting::METHOD => self.parse_send::<RangeFormatting>(id, msg),
            OnTypeFormatting::METHOD => self.parse_send::<OnTypeFormatting>(id, msg),
            LinkedEditingRange::METHOD => self.parse_send::<LinkedEditingRange>(id, msg),
            MonikerRequest::METHOD => self.parse_send::<MonikerRequest>(id, msg),
            DocumentDiagnostic::METHOD => self.parse_send::<DocumentDiagnostic>(id, msg),
            WorkspaceDiagnostic::METHOD => self.parse_send::<WorkspaceDiagnostic>(id, msg),
            other => self.send_error(Some(id), -32600, format!("{other} is not supported")),
        }
    }

    fn handle_notification(&mut self, msg: &Value, method: &str) -> ELSResult<()> {
        match method {
            "initialized" => {
                self.flags.client_initialized.set();
                self.ask_auto_save()?;
                self.register_watched_files()?;
                self.send_log("successfully bound")
            }
            "exit" => self.exit(),
            "textDocument/didOpen" => {
                // Waiting for the initial workspace check is legitimate progress,
                // not a stuck loop: keep the in-flight timestamp fresh so the
                // watchdog does not kill the server during a slow first check.
                while !self
                    .flags
                    .workspace_checked
                    .wait_timeout(Duration::from_millis(100))
                {
                    self.in_flight_since
                        .store(Self::now_millis(), Ordering::Relaxed);
                }
                let params = DidOpenTextDocumentParams::deserialize(msg["params"].clone())?;
                let uri = NormalizedUrl::new(params.text_document.uri);
                self.send_log(format!("{method}: {uri}"))?;
                let code = params.text_document.text;
                let ver = params.text_document.version;
                self.file_cache.open(&uri, code.clone(), ver);
                let token = self.start_work_done_progress("checking files ...");
                let mut checked = Set::new();
                let check_lock = self.check_lock.clone();
                let guard = check_lock.lock().unwrap_or_else(|e| e.into_inner());
                let res = self.check_file(uri.clone(), code, &mut checked);
                drop(guard);
                // self.send_empty_diagnostics(checked)?;
                self.stop_work_done_progress(token, "checking done");
                res
            }
            "textDocument/didSave" => {
                let params = DidSaveTextDocumentParams::deserialize(msg["params"].clone())?;
                let uri = NormalizedUrl::new(params.text_document.uri);
                self.send_log(format!("{method}: {uri}"))?;
                let code = self.file_cache.get_entire_code(&uri)?;
                let token = self.start_work_done_progress("checking files ...");
                let res = self.recheck_file(uri, code);
                self.stop_work_done_progress(token, "checking done");
                res
            }
            "textDocument/didChange" => {
                let params = DidChangeTextDocumentParams::deserialize(msg["params"].clone())?;
                // Check before updating, because `x.`/`x::` will result in an error
                // Checking should only be performed when needed for completion, i.e., when a trigger character is entered or at the beginning of a line
                // A client may batch edits into one notification, or send none at
                // all -- indexing `[0]` unconditionally would panic on the latter.
                if params.content_changes.first().is_some_and(|change| {
                    TRIGGER_CHARS.contains(&&change.text[..])
                        || change.range.is_some_and(|r| r.start.character == 0)
                }) {
                    let uri = NormalizedUrl::new(params.text_document.uri.clone());
                    self.quick_check_file(uri)?;
                }
                let uri = NormalizedUrl::new(params.text_document.uri.clone());
                if !self.file_cache.incremental_update(params) {
                    // The cached text is no longer what the client has; serving
                    // completions out of it would splice its contents into the
                    // document. Disk is the only text the server can still get.
                    let _ = self.file_cache.reload_from_disk(&uri);
                }
                Ok(())
            }
            "textDocument/didClose" => {
                // Accept both a spec `DidCloseTextDocumentParams` (`{textDocument: {uri}}`)
                // and a bare `TextDocumentIdentifier` (`{uri}`) that some clients send.
                let td = msg["params"].get("textDocument").unwrap_or(&msg["params"]);
                let uri_str = td["uri"]
                    .as_str()
                    .ok_or("textDocument/didClose: missing uri")?;
                let uri = NormalizedUrl::parse(uri_str)?;
                self.send_log(format!("{method}: {uri}"))?;
                self.file_cache.remove(&uri);
                // drop diagnostics for the closed document
                let mut closed = Set::new();
                closed.insert(uri);
                self.send_empty_diagnostics(closed)
            }
            "$/cancelRequest" => {
                for id in self.internal_ids(&msg["params"]["id"]) {
                    let task = self.scheduler.cancel(id);
                    if task.is_some() {
                        _log!(self, "cancellation approved: {id}");
                    }
                }
                Ok(())
            }
            "workspace/didChangeWatchedFiles" => {
                let params = DidChangeWatchedFilesParams::deserialize(msg["params"].clone())?;
                self.handle_did_change_watched_files(params)
            }
            "workspace/didChangeConfiguration" => {
                let params = DidChangeConfigurationParams::deserialize(msg["params"].clone())?;
                self.apply_client_settings(&params.settings);
                self.send_log("updated configuration")
            }
            _ => self.send_log(format!("received notification: {method}")),
        }
    }

    fn handle_response(&mut self, id: i64, msg: &Value) -> ELSResult<()> {
        match id {
            HEALTH_CHECKER_ID => {
                self.channels
                    .as_ref()
                    .ok_or("channels not found")?
                    .health_check
                    .send(WorkerMessage::Request(0, ()))?;
            }
            _ => {
                _log!(self, "msg: {msg}");
                if msg.get("error").is_none() && self.awaited_answers.borrow().contains(&id) {
                    self.client_answers.borrow_mut().insert(id, msg.clone());
                }
            }
        }
        Ok(())
    }

    pub(crate) fn get_mod_ctx(
        &self,
        uri: &NormalizedUrl,
    ) -> Option<MappedRwLockReadGuard<'_, ModuleContext>> {
        let path = uri.to_file_path().ok()?;
        let ent = self.get_module(&path)?;
        Some(MappedRwLockReadGuard::map(ent, |ent| &ent.module))
    }

    /// The module as it was checked last: while it is being checked again, that is the
    /// version before.
    pub(crate) fn get_module(&self, path: &Path) -> Option<MappedRwLockReadGuard<'_, ModuleEntry>> {
        self.shared
            .get_module(path)
            .or_else(|| self.previous.get(path))
    }

    pub(crate) fn get_raw_mod_ctx(
        &self,
        uri: &NormalizedUrl,
        timeout: std::time::Duration,
    ) -> Option<&ModuleContext> {
        let path = uri.to_file_path().ok()?;
        self.shared
            .raw_ref_ctx_with_timeout(&path, timeout)
            .or_else(|| {
                self.previous
                    .raw_ref_ctx_with_timeout(path.as_path(), timeout)
            })
    }

    /// Inherited checker over the shared module cache.
    /// Only this file is dropped from the cache (imported modules stay), and kept in
    /// `previous` until it is checked;
    /// dependents are rebuilt by [`Self::check_file`].
    pub(crate) fn get_checker(&self, path: PathBuf) -> Checker {
        let shared = self.shared.clone();
        let mod_path = NormalizedPathBuf::from(&path);
        shared.mod_cache.move_to(&self.previous, &mod_path);
        shared.py_mod_cache.move_to(&self.previous, &mod_path);
        shared.clear_path(&mod_path);
        Checker::inherit(self.cfg.inherit(path), shared)
    }

    pub(crate) fn steal_lowerer(&mut self, uri: &NormalizedUrl) -> Option<(ASTLowerer, IRs)> {
        let path = uri.to_file_path().ok()?;
        let module = self.shared.remove_module(&path)?;
        let lowerer = ASTLowerer::new_with_ctx(module.module);
        Some((
            lowerer,
            IRs::new(module.id, module.ast, module.hir, module.status),
        ))
    }

    pub(crate) fn restore_lowerer(
        &mut self,
        uri: NormalizedUrl,
        mut lowerer: ASTLowerer,
        irs: IRs,
    ) {
        let module = lowerer.pop_mod_ctx().unwrap();
        let entry = ModuleEntry::new(irs.id, irs.ast, irs.hir, module, irs.status);
        self.restore_entry(uri, entry);
    }

    /// `loc` as an LSP range in `uri`.
    ///
    /// A `Location` counts columns in `char`s (the lexer's unit) and LSP in
    /// UTF-16 code units; `FileCache::to_lsp_pos` tells them apart with the
    /// line's text. Every location that is sent to the client goes through
    /// this (or the siblings below), never through `util::char_range_of`.
    pub(crate) fn loc_to_range(
        &self,
        uri: &NormalizedUrl,
        loc: impl erg_common::traits::Locational,
    ) -> Option<lsp_types::Range> {
        let range = util::char_range_of(loc.loc())?;
        Some(self.file_cache.to_lsp_range(uri, range))
    }

    /// The start of `loc` as an LSP position in `uri`.
    pub(crate) fn loc_to_pos(
        &self,
        uri: &NormalizedUrl,
        loc: impl erg_common::traits::Locational,
    ) -> Option<Position> {
        let pos = util::char_pos_of(loc.loc())?;
        Some(self.file_cache.to_lsp_pos(uri, pos))
    }

    /// A zero-width `Location` at the LSP position `pos` in `uri`, for
    /// comparing with tokens and HIR nodes.
    pub(crate) fn pos_to_loc(
        &self,
        uri: &NormalizedUrl,
        pos: Position,
    ) -> erg_common::error::Location {
        util::char_pos_to_loc(self.file_cache.to_erg_pos(uri, pos))
    }

    /// `abs` as an LSP range, converted with the text of the module it names.
    pub(crate) fn abs_loc_to_range(
        &self,
        abs: &erg_compiler::varinfo::AbsLocation,
    ) -> Option<lsp_types::Range> {
        let uri = NormalizedUrl::from_file_path(abs.module.as_ref()?).ok()?;
        self.loc_to_range(&uri, abs.loc)
    }

    /// `abs` as an LSP location (its module's uri and the converted range).
    pub(crate) fn abs_loc_to_lsp_loc(
        &self,
        abs: &erg_compiler::varinfo::AbsLocation,
    ) -> Option<lsp_types::Location> {
        let uri = NormalizedUrl::from_file_path(abs.module.as_ref()?).ok()?;
        let range = self.loc_to_range(&uri, abs.loc)?;
        Some(lsp_types::Location::new(uri.raw(), range))
    }

    pub(crate) fn get_visitor(&self, uri: &NormalizedUrl) -> Option<HIRVisitor<'_>> {
        let path = uri.to_file_path().ok()?;
        let Some(ent) = self.get_module(&path) else {
            _log!(self, "module not found: {uri}");
            return None;
        };
        ent.hir.as_ref()?;
        let hir = MappedRwLockReadGuard::map(ent, |ent| ent.hir.as_ref().unwrap());
        Some(HIRVisitor::new(hir, &self.file_cache, uri.clone()))
    }

    pub(crate) fn get_searcher(
        &self,
        uri: &NormalizedUrl,
        kind: ExprKind,
    ) -> Option<HIRVisitor<'_>> {
        let path = uri.to_file_path().ok()?;
        let ent = self.get_module(&path)?;
        ent.hir.as_ref()?;
        let hir = MappedRwLockReadGuard::map(ent, |ent| ent.hir.as_ref().unwrap());
        Some(HIRVisitor::new_searcher(
            hir,
            &self.file_cache,
            uri.clone(),
            kind,
        ))
    }

    pub(crate) fn get_local_ctx(&self, uri: &NormalizedUrl, pos: Position) -> Vec<&Context> {
        let mut ctxs = vec![];
        if let Some(mod_ctx) = self.get_raw_mod_ctx(uri, Duration::from_millis(100)) {
            if let Some(visitor) = self.get_visitor(uri) {
                // FIXME:
                let mut ns = visitor.get_namespace(pos);
                if &mod_ctx.context.name[..] == "<module>" {
                    ns[0] = "<module>".into();
                }
                for i in 1..ns.len() {
                    let ns = ns[..=ns.len() - i].join("");
                    if let Some(ctx) = mod_ctx.scope.get(&ns[..]) {
                        ctxs.push(ctx);
                    }
                }
            }
            ctxs.push(&mod_ctx.context);
        }
        let builtin_ctx = self.get_raw_builtin_module();
        ctxs.extend(builtin_ctx);
        ctxs
    }

    pub(crate) fn _get_all_ctxs(&self) -> Vec<&ModuleContext> {
        let mut ctxs = vec![];
        ctxs.extend(self.shared.raw_modules().map(|ent| &ent.module));
        ctxs
    }

    /// the ctx of `uri` is not included
    pub(crate) fn get_neighbor_ctxs(&self, uri: &NormalizedUrl) -> Vec<&Context> {
        let mut ctxs = vec![];
        if let Ok(dir) = uri
            .to_file_path()
            .and_then(|p| p.parent().ok_or(())?.read_dir().map_err(|_| ()))
        {
            for neighbor in dir {
                let Ok(neighbor) = neighbor else {
                    continue;
                };
                let neighbor_uri = NormalizedUrl::from_file_path(neighbor.path()).unwrap();
                if &neighbor_uri == uri {
                    continue;
                }
                if let Some(mod_ctx) =
                    self.get_raw_mod_ctx(&neighbor_uri, Duration::from_millis(50))
                {
                    ctxs.push(&mod_ctx.context);
                }
            }
        }
        ctxs
    }

    pub(crate) fn get_receiver(
        &self,
        uri: &NormalizedUrl,
        attr_marker_pos: Position,
    ) -> ELSResult<Option<Expr>> {
        let maybe_token = self.file_cache.get_receiver(uri, attr_marker_pos);
        if let Some(token) = maybe_token {
            let expr = if let Some(visitor) = self.get_visitor(uri) {
                if let Some(expr) = self
                    .loc_to_pos(uri, token.loc())
                    .and_then(|pos| visitor.get_min_expr(pos).cloned())
                {
                    Some(expr)
                } else {
                    _log!(self, "expr not found: {token}");
                    None
                }
            } else {
                None
            };
            Ok(expr)
        } else {
            self.send_log("token not found")?;
            Ok(None)
        }
    }

    /// The type of the receiver of the attribute, and where its attributes are looked up.
    ///
    /// `x.` is a syntax error, and a check drops the chunk with the error. If the background
    /// check was faster than the request, the receiver is only in the version before.
    pub(crate) fn get_receiver_and_ctxs(
        &self,
        uri: &NormalizedUrl,
        attr_marker_pos: Position,
    ) -> ELSResult<(Option<Type>, Vec<&Context>)> {
        let Some(token) = self.file_cache.get_receiver(uri, attr_marker_pos) else {
            self.send_log("token not found")?;
            return Ok((None, vec![]));
        };
        let Some(pos) = self.loc_to_pos(uri, token.loc()) else {
            return Ok((None, vec![]));
        };
        if let (Some(module), Some(visitor)) = (
            self.get_raw_mod_ctx(uri, Duration::from_millis(100)),
            self.get_visitor(uri),
        ) && let Some((t, ctxs)) = Self::receiver_in(module, &visitor, pos)
        {
            return Ok((Some(t), ctxs));
        }
        _log!(self, "expr not found: {token}");
        let Ok(path) = uri.to_file_path() else {
            return Ok((None, vec![]));
        };
        let module = self
            .previous
            .raw_ref_ctx_with_timeout(path.as_path(), Duration::from_millis(100));
        let hir = self
            .previous
            .get(path.as_path())
            .and_then(|ent| MappedRwLockReadGuard::try_map(ent, |ent| ent.hir.as_ref()).ok());
        if let (Some(module), Some(hir)) = (module, hir) {
            let visitor = HIRVisitor::new(hir, &self.file_cache, uri.clone());
            if let Some((t, ctxs)) = Self::receiver_in(module, &visitor, pos) {
                return Ok((Some(t), ctxs));
            }
        }
        Ok((None, vec![]))
    }

    fn receiver_in<'m>(
        module: &'m ModuleContext,
        visitor: &HIRVisitor,
        pos: Position,
    ) -> Option<(Type, Vec<&'m Context>)> {
        let expr = visitor.get_min_expr(pos)?;
        let context = &module.context;
        let type_ctxs = context.get_nominal_super_type_ctxs(expr.ref_t());
        let mut ctxs: Vec<_> = type_ctxs
            .unwrap_or_default()
            .into_iter()
            .map(|ctx| &ctx.ctx)
            .collect();
        if let Ok(singular_ctxs) = context.get_singular_ctxs_by_hir_expr(expr, context) {
            ctxs.extend(singular_ctxs);
        }
        Some((expr.t(), ctxs))
    }

    pub(crate) fn get_raw_builtin_module(&self) -> Option<&Context> {
        self.shared.raw_ref_builtins_ctx().map(|mc| &mc.context)
    }

    /// Forgets the module of `uri` and those of the files that import it, directly or
    /// not, and returns all of these files.
    ///
    /// Not `SharedCompilerResource::clear`, which does not tell what it cleared, so
    /// that it can be checked again.
    pub(crate) fn clear_cache(&mut self, uri: &NormalizedUrl) -> Vec<NormalizedUrl> {
        let mut cleared = vec![uri.clone()];
        let mut i = 0;
        while let Some(uri) = cleared.get(i).cloned() {
            for dependent in self.dependents_of(&uri) {
                if !cleared.contains(&dependent) {
                    cleared.push(dependent);
                }
            }
            let path = NormalizedPathBuf::from(util::uri_to_path(&uri));
            self.shared.const_calls.remove_module(&path);
            self.shared.clear_path(&path);
            self.previous.remove(&path);
            i += 1;
        }
        cleared
    }

    #[allow(unused)]
    pub fn get_file_cache(&self) -> &FileCache {
        &self.file_cache
    }

    pub fn remove_module_entry(&mut self, uri: &NormalizedUrl) -> Option<ModuleEntry> {
        let path = uri.to_file_path().ok()?;
        self.shared.remove_module(&path)
    }

    pub fn insert_module_entry(&mut self, uri: NormalizedUrl, entry: ModuleEntry) {
        let Ok(path) = uri.to_file_path() else {
            return;
        };
        self.shared.insert_module(path.into(), entry);
    }

    pub fn get_hir(&self, uri: &NormalizedUrl) -> Option<MappedRwLockReadGuard<'_, HIR>> {
        let path = uri.to_file_path().ok()?;
        let ent = self.get_module(&path)?;
        MappedRwLockReadGuard::try_map(ent, |ent| ent.hir.as_ref()).ok()
    }

    pub fn steal_entry(&self, uri: &NormalizedUrl) -> Option<ModuleEntry> {
        let path = uri.to_file_path().ok()?;
        self.shared.remove_module(&path)
    }

    pub fn restore_entry(&self, uri: NormalizedUrl, entry: ModuleEntry) {
        let path = uri.to_file_path().unwrap();
        self.shared.insert_module(path.into(), entry);
    }

    pub fn get_ast(&self, uri: &NormalizedUrl) -> Option<MappedRwLockReadGuard<'_, Module>> {
        let path = uri.to_file_path().ok()?;
        let ent = self.shared.get_module(&path)?;
        MappedRwLockReadGuard::try_map(ent, |ent| ent.ast.as_ref()).ok()
    }

    pub fn get_warns(&self, uri: &NormalizedUrl) -> Option<Vec<CompileWarning>> {
        let path = NormalizedPathBuf::from(uri.to_file_path().ok()?);
        Some(self.shared.warns.get(&path).into_iter().collect())
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ignores_hidden_and_cache_dirs() {
        let root = std::env::temp_dir().join(format!("els_ignored_dir_{}", std::process::id()));
        std::fs::create_dir_all(root.join("target/tmp")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("target/CACHEDIR.TAG"), "").unwrap();
        let ignored = |path: &str| is_in_ignored_dir(&root, &root.join(path));
        assert!(ignored(".claude/worktrees/x/a.er"));
        assert!(ignored("target/tmp/a.er"));
        assert!(!ignored("a.er"));
        assert!(!ignored("src/a.er"));
        // the root itself may be in a hidden directory
        let worktree = root.join(".claude/worktrees/x");
        assert!(!is_in_ignored_dir(&worktree, &worktree.join("a.er")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn apply_client_settings_reads_els_disable_enable_indent() {
        let mut server: ErgLanguageServer = Server::new(ErgConfig::default(), None);
        server.apply_client_settings(&json!({
            "els": { "disable": ["hover"], "enable": ["lint"], "indent": 2 }
        }));
        assert!(
            server
                .disabled_features
                .borrow()
                .contains(&DefaultFeatures::Hover)
        );
        assert!(
            server
                .opt_features
                .borrow()
                .contains(&OptionalFeatures::Lint)
        );
        assert_eq!(server.cfg.fmt.indent, 2);
    }

    #[test]
    fn apply_client_settings_accepts_erg_els_nesting_and_a_string() {
        let mut server: ErgLanguageServer = Server::new(ErgConfig::default(), None);
        server.apply_client_settings(&json!({
            "erg": { "els": { "disable": "diagnostics" } }
        }));
        assert!(
            server
                .disabled_features
                .borrow()
                .contains(&DefaultFeatures::Diagnostics)
        );
    }

    #[test]
    fn apply_client_settings_ignores_unknown_feature_names() {
        let mut server: ErgLanguageServer = Server::new(ErgConfig::default(), None);
        server.apply_client_settings(&json!({
            "els": { "disable": ["not-a-feature", "hover"] }
        }));
        assert_eq!(
            *server.disabled_features.borrow(),
            vec![DefaultFeatures::Hover]
        );
    }
}

#[cfg(test)]
mod check_tests {
    use super::*;

    /// A server that has checked `x = 1`
    fn server(name: &str) -> (Server, mpsc::Receiver<Value>, NormalizedUrl) {
        let (sender, receiver) = mpsc::channel();
        let cfg = ErgConfig {
            mode: ErgMode::LanguageServer,
            ..Default::default()
        };
        let mut server = Server::new(cfg, Some(sender));
        let path = std::env::temp_dir().join(format!("els_{}_{name}.er", std::process::id()));
        let uri = NormalizedUrl::from_file_path(path).unwrap();
        let code = "x = 1\n".to_string();
        server.file_cache.update(&uri, code.clone(), Some(1));
        server
            .check_file(uri.clone(), code, &mut Set::new())
            .unwrap();
        (server, receiver, uri)
    }

    #[test]
    fn a_panicking_request_is_answered() {
        let (mut server, receiver, uri) = server("panic");
        let params = lsp_types::HoverParams {
            text_document_position_params: lsp_types::TextDocumentPositionParams::new(
                lsp_types::TextDocumentIdentifier::new(uri.raw()),
                Position::new(0, 0),
            ),
            work_done_progress_params: Default::default(),
        };
        server.execute_request::<HoverRequest>(42, params, |_, _| panic!("boom"));
        let answer = receiver
            .try_iter()
            .find(|msg| msg.get("id") == Some(&json!(42)))
            .expect("no answer");
        assert_eq!(answer["error"]["code"], json!(INTERNAL_ERROR));
    }

    #[test]
    fn a_request_is_cancelled_by_its_string_id() {
        let (mut server, receiver, uri) = server("cancel_string");
        let id = server.intern_request_id(&json!("abc"));
        server
            .dispatch(json!({
                "jsonrpc": "2.0",
                "method": "$/cancelRequest",
                "params": { "id": "abc" },
            }))
            .unwrap();
        let params = lsp_types::HoverParams {
            text_document_position_params: lsp_types::TextDocumentPositionParams::new(
                lsp_types::TextDocumentIdentifier::new(uri.raw()),
                Position::new(0, 0),
            ),
            work_done_progress_params: Default::default(),
        };
        server.execute_request::<HoverRequest>(id, params, |_, _| Ok(None));
        let answer = receiver
            .try_iter()
            .find(|msg| msg.get("id") == Some(&json!("abc")))
            .expect("no answer");
        assert_eq!(answer["error"]["code"], json!(REQUEST_CANCELLED));
        assert!(server.interned_ids.borrow().is_empty());
    }

    #[test]
    fn headers() {
        assert_eq!(parse_header("Content-Length: 12\r\n").unwrap(), Some(12));
        assert_eq!(parse_header("content-length:12\r\n").unwrap(), Some(12));
        for ok in [
            "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\n",
            "Content-Type: application/vscode-jsonrpc;charset=utf8\r\n",
            "Content-Type: application/vscode-jsonrpc\r\n",
            "Content-Type: utf8\r\n",
            "X-Unknown: a b c\r\n",
        ] {
            assert_eq!(parse_header(ok).unwrap(), None, "{ok}");
        }
        for bad in [
            "Content-Type: application/vscode-jsonrpc; charset=utf-16\r\n",
            "Content-Type: latin1\r\n",
            "Content-Length: x\r\n",
            "garbage\r\n",
        ] {
            assert!(parse_header(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn requests_are_answered_during_a_check() {
        let (server, _receiver, uri) = server("during_a_check");
        let path = uri.to_file_path().unwrap();
        // the module is being checked from here on
        let _checker = server.get_checker(path.clone());
        assert!(server.shared.get_module(&path).is_none());
        assert!(server.get_mod_ctx(&uri).is_some());
        assert!(server.get_raw_mod_ctx(&uri, Duration::ZERO).is_some());
        assert!(server.get_visitor(&uri).is_some());
        assert!(server.get_hir(&uri).is_some());
    }

    #[test]
    fn restart_does_not_disturb_running_checks() {
        let (mut server, _receiver, uri) = server("restart");
        let path = NormalizedPathBuf::from(uri.to_file_path().unwrap());
        // what a check in another thread holds
        let shared = server.shared.clone();
        shared.graph.add_node_if_none(&path);
        shared.promises.mark_as_joined(path.clone());
        server.restart();
        assert!(shared.graph.get_node(&path).is_some());
        assert!(shared.promises.is_joined(&path));
        // and the server starts over
        assert!(server.get_mod_ctx(&uri).is_none());
        assert!(server.shared.raw_ref_builtins_ctx().is_some());
    }
}
