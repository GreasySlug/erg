use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use erg_common::spawn::safe_yield;
use lsp_types::notification::{DidChangeConfiguration, DidChangeWatchedFiles};
use lsp_types::request::{
    CallHierarchyOutgoingCalls, CallHierarchyPrepare, CodeActionRequest, DocumentLinkRequest,
    ExecuteCommand, Formatting, GotoDeclaration, GotoImplementation, GotoImplementationParams,
    HoverRequest, LinkedEditingRange, MonikerRequest, OnTypeFormatting, PrepareRenameRequest,
    RangeFormatting, WillRenameFiles, WorkspaceSymbol,
};
use lsp_types::{
    ApplyWorkspaceEditParams, CallHierarchyOutgoingCallsParams, CallHierarchyPrepareParams,
    CodeActionContext, CodeActionOrCommand, CodeActionParams, CompletionResponse,
    DiagnosticSeverity, DidChangeConfigurationParams, DidChangeWatchedFilesParams, DocumentChanges,
    DocumentFormattingParams, DocumentLinkParams, DocumentOnTypeFormattingParams,
    DocumentRangeFormattingParams, DocumentSymbolResponse, ExecuteCommandParams, FileChangeType,
    FileEvent, FileRename, FoldingRange, FoldingRangeKind, FormattingOptions, GotoDefinitionParams,
    GotoDefinitionResponse, HoverContents, HoverParams, InlayHintLabel, LinkedEditingRangeParams,
    MarkedString, MonikerParams, Position, PrepareRenameResponse, Range, RenameFilesParams,
    TextDocumentIdentifier, TextDocumentPositionParams, TextEdit, WorkspaceSymbolParams,
};
const FILE_A: &str = "tests/a.er";
const FILE_B: &str = "tests/b.er";
const FILE_C: &str = "tests/c.er";
const FILE_IMPORTS: &str = "tests/imports.er";
const FILE_INVALID_SYNTAX: &str = "tests/invalid_syntax.er";
const FILE_RETRIGGER: &str = "tests/retrigger.er";
const FILE_TOLERANT_COMPLETION: &str = "tests/tolerant_completion.er";
const FILE_WITH_LENGTH: &str = "tests/with_length.er";
const FILE_PREPARE_RENAME: &str = "tests/prepare_rename.er";
const FILE_INHERIT_LENS: &str = "tests/inherit_lens.er";
const FILE_CALL_HIERARCHY: &str = "tests/call_hierarchy.er";
const FILE_FOLD: &str = "tests/fold.er";
const FILE_UNUSED_VARS: &str = "tests/unused_vars.er";
const FILE_COMMENTS: &str = "tests/comments.er";
const FILE_QUANTIFIED: &str = "tests/quantified.er";
const FILE_INLAY_HINT: &str = "tests/inlay_hint.er";
const FILE_MULTI_IMPORT: &str = "tests/multi_import.er";
const FILE_SUB_MOD: &str = "tests/sub/mod.er";
const FILE_IME: &str = "tests/ime.er";
const FILE_INLINE_VAR: &str = "tests/inline_var.er";
const FILE_EXTRACT: &str = "tests/extract.er";
const FILE_ASTRAL: &str = "tests/astral.er";
const FILE_ASTRAL_ERR: &str = "tests/astral_err.er";

use els::{
    DocumentDiagnostic, DocumentDiagnosticParams, DocumentDiagnosticReport, NormalizedUrl, Server,
    TypeHierarchyPrepare, TypeHierarchyPrepareParams, TypeHierarchySubtypes,
    TypeHierarchySubtypesParams, TypeHierarchySupertypes, TypeHierarchySupertypesParams,
    WorkspaceDiagnostic, WorkspaceDiagnosticParams, WorkspaceDocumentDiagnosticReport,
};
use erg_proc_macros::exec_new_thread;
use molc::{add_char, delete_line, oneline_range};
use serde_json::json;

/// The background check publishes too: what it sent before the last change, or the empty
/// list that clears the previous diagnostics, may come first.
fn wait_nonempty_diagnostics_for(
    client: &mut molc::FakeClient<Server>,
    uri: &NormalizedUrl,
) -> Result<lsp_types::PublishDiagnosticsParams, Box<dyn std::error::Error>> {
    loop {
        let diags = wait_diagnostics_for(client, uri)?;
        if !diags.diagnostics.is_empty() {
            return Ok(diags);
        }
    }
}

/// The files of a test: a copy of `tests/`, removed when the test ends.
struct Fixtures(PathBuf);

impl Fixtures {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let id = COUNT.fetch_add(1, Ordering::Relaxed);
        let root =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("els_{}_{id}", std::process::id()));
        for dir in ["tests", "tests/sub"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|ext| ext == "er") {
                    std::fs::copy(&path, root.join(&path)).unwrap();
                }
            }
        }
        Self(root)
    }
}

impl Drop for Fixtures {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The copy of the file that belongs to the running test.
///
/// The servers of all tests are in one process and share the contents of the files (`VFS`):
/// with the same files, a test would see what the others make of them.
fn fixture(file: &str) -> PathBuf {
    thread_local! {
        static FIXTURES: Fixtures = Fixtures::new();
    }
    FIXTURES.with(|fixtures| fixtures.0.join(file))
}

fn wait_diagnostics_for(
    client: &mut molc::FakeClient<Server>,
    uri: &NormalizedUrl,
) -> Result<lsp_types::PublishDiagnosticsParams, Box<dyn std::error::Error>> {
    for _ in 0..32 {
        let diags = client.wait_diagnostics()?;
        if NormalizedUrl::new(diags.uri.clone()) == *uri {
            return Ok(diags);
        }
    }
    Err(format!("timed out waiting for diagnostics of {uri}").into())
}

#[test]
fn test_open() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.wait_messages(3)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    // log, work-done, etc.
    client.wait_messages(6)?;
    assert!(client.responses.iter().any(|val| {
        val.to_string()
            .contains("tests/a.er passed, found warns: 0")
    }));
    Ok(())
}

#[test]
fn test_completion() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri_a = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    let uri_b = NormalizedUrl::from_file_path(fixture(FILE_B).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    client.notify_change(uri_a.clone().raw(), add_char(2, 0, "x"))?;
    client.notify_change(uri_a.clone().raw(), add_char(2, 1, "."))?;
    let resp = client.request_completion(uri_a.raw(), 2, 2, ".")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(items.len() >= 40);
        assert!(items.iter().any(|item| item.label == "abs"));
    } else {
        return Err(format!("{}: not items: {resp:?}", line!()).into());
    }
    client.notify_open(&fixture(FILE_B).to_string_lossy())?;
    client.notify_change(uri_b.clone().raw(), add_char(6, 20, "."))?;
    let resp = client.request_completion(uri_b.raw(), 6, 21, ".")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(items.iter().any(|item| item.label == "a"));
    } else {
        return Err(format!("{}: not items: {resp:?}", line!()).into());
    }
    Ok(())
}

/// An IME commits Japanese at the end of a buffer that has no trailing newline,
/// and the user keeps typing. The columns the client sends are UTF-16 units; the
/// cache splices by byte, so mixing the two used to leave a byte index inside
/// `お` and kill the message loop. The loop's supervisor restarts in-process, so
/// the client never re-sends the document and every later edit landed in a
/// buffer it never had -- which is how completions started pasting the buffer's
/// own Japanese into the file.
#[test]
fn test_multibyte_edits_keep_the_buffer_in_sync() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_IME).canonicalize()?)?;
    client.notify_open(&fixture(FILE_IME).to_string_lossy())?;
    client.notify_change(uri.clone().raw(), add_char(2, 0, "お"))?;
    // the keystroke after a multi-byte character at EOF
    client.notify_change(uri.clone().raw(), add_char(2, 1, "はよう"))?;
    client.notify_change(uri.clone().raw(), add_char(2, 4, "\nx"))?;
    client.notify_change(uri.clone().raw(), add_char(3, 1, "."))?;
    let resp = client.request_completion(uri.raw(), 3, 2, ".")?;
    let Some(CompletionResponse::Array(items)) = resp else {
        return Err(format!("{}: not items: {resp:?}", line!()).into());
    };
    // the server is alive and still resolved `x` as the receiver
    assert!(items.iter().any(|item| item.label == "abs"));
    for item in &items {
        let inserted = item.insert_text.as_deref().unwrap_or_default();
        assert!(
            !inserted.chars().any(|c| "おはよう".contains(c)),
            "completion would paste the buffer's Japanese back: {item:?}"
        );
    }
    Ok(())
}

#[test]
fn test_completion_item_resolve() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri_a = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    client.notify_change(uri_a.clone().raw(), add_char(2, 0, "x"))?;
    client.notify_change(uri_a.clone().raw(), add_char(2, 1, "."))?;
    let resp = client.request_completion(uri_a.clone().raw(), 2, 2, ".")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(items.len() >= 40);
        assert!(items.iter().any(|item| item.label == "abs"));
        let Some(item) = items.into_iter().find(|item| item.label == "bit_count") else {
            return Err("`bit_count` method not found".into());
        };
        assert!(item.documentation.is_none());
        let resolved = client.request_completion_item_resolve(item)?;
        assert_eq!(resolved.label, "bit_count");
        assert!(resolved.documentation.is_some());
    } else {
        return Err(format!("not items: {resp:?}").into());
    }
    Ok(())
}

#[test]
fn test_neighbor_completion() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    client.notify_open(&fixture(FILE_B).to_string_lossy())?;
    let resp = client.request_completion(uri.raw(), 2, 0, "n")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(items.len() >= 40);
        assert!(
            items
                .iter()
                .any(|item| item.label == "neighbor (import from b)")
        );
        Ok(())
    } else {
        Err(format!("not items: {resp:?}").into())
    }
}

#[test]
fn test_pymodule_completion() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    while !client.server.flags.builtin_modules_loaded() {
        safe_yield();
    }
    client.notify_change(uri.clone().raw(), add_char(2, 0, "c"))?;
    let resp = client.request_completion(uri.raw(), 2, 0, "c")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(items.len() >= 100);
        assert!(
            items
                .iter()
                .any(|item| item.label == "cos (import from math)")
        );
        Ok(())
    } else {
        Err(format!("not items: {resp:?}").into())
    }
}

#[test]
fn test_completion_retrigger() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_RETRIGGER).canonicalize()?)?;
    client.notify_open(&fixture(FILE_RETRIGGER).to_string_lossy())?;
    let _ = client.wait_diagnostics()?;
    client.notify_change(uri.clone().raw(), add_char(2, 7, "n"))?;
    let resp = client.request_completion(uri.clone().raw(), 2, 7, "n")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(!items.is_empty());
        assert!(items.iter().any(|item| item.label == "print!"));
    } else {
        return Err(format!("{}: not items: {resp:?}", line!()).into());
    }
    client.notify_change(uri.clone().raw(), add_char(3, 15, "t"))?;
    let resp = client.request_completion(uri.raw(), 3, 15, "t")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(!items.is_empty());
        assert!(items.iter().any(|item| item.label == "bit_count"));
        assert!(items.iter().any(|item| item.label == "bit_length"));
    } else {
        return Err(format!("{}: not items: {resp:?}", line!()).into());
    }
    Ok(())
}

#[test]
fn test_tolerant_completion() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_TOLERANT_COMPLETION).canonicalize()?)?;
    client.notify_open(&fixture(FILE_TOLERANT_COMPLETION).to_string_lossy())?;
    let _ = client.wait_diagnostics()?;
    client.notify_change(uri.clone().raw(), add_char(5, 16, "."))?;
    let resp = client.request_completion(uri.clone().raw(), 5, 17, ".")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(items.len() >= 40);
        assert!(items.iter().any(|item| item.label == "capitalize"));
    } else {
        return Err(format!("{}: not items: {resp:?}", line!()).into());
    }
    client.notify_change(uri.clone().raw(), add_char(5, 14, "."))?;
    let resp = client.request_completion(uri.clone().raw(), 5, 15, ".")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(items.len() >= 40);
        assert!(items.iter().any(|item| item.label == "abs"));
    } else {
        return Err(format!("{}: not items: {resp:?}", line!()).into());
    }
    client.notify_change(uri.clone().raw(), add_char(2, 9, "."))?;
    let resp = client.request_completion(uri.raw(), 2, 10, ".")?;
    if let Some(CompletionResponse::Array(items)) = resp {
        assert!(items.len() >= 10);
        assert!(items.iter().any(|item| item.label == "pi"));
        Ok(())
    } else {
        Err(format!("{}: not items: {resp:?}", line!()).into())
    }
}

/// The background check may run between `math.` being typed and the completion being requested.
/// `math.` is a syntax error, so what is checked then has no `math` in that place.
#[test]
fn test_completion_after_background_check() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let path = fixture(FILE_TOLERANT_COMPLETION).canonicalize()?;
    let uri = NormalizedUrl::from_file_path(path)?;
    client.notify_open(&fixture(FILE_TOLERANT_COMPLETION).to_string_lossy())?;
    // the background check only looks at files that have changed since it saw them first
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let _ = client.wait_diagnostics()?;
    client.notify_change(uri.clone().raw(), add_char(2, 9, "."))?;
    while !wait_diagnostics_for(&mut client, &uri)?
        .diagnostics
        .iter()
        .any(|diag| diag.range.start.line == 2 && diag.message.contains("syntax"))
    {}
    let resp = client.request_completion(uri.raw(), 2, 10, ".")?;
    let Some(CompletionResponse::Array(items)) = resp else {
        return Err(format!("not items: {resp:?}").into());
    };
    assert!(items.iter().any(|item| item.label == "pi"), "{items:?}");
    Ok(())
}

#[test]
#[exec_new_thread]
fn test_rename() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let edit = client
        .request_rename(uri.clone().raw(), 1, 5, "y")?
        .unwrap();
    assert!(
        edit.changes
            .is_some_and(|changes| changes.values().next().unwrap().len() == 2)
    );
    client.notify_open(&fixture(FILE_C).to_string_lossy())?;
    client.notify_open(&fixture(FILE_B).to_string_lossy())?;
    let uri_b = NormalizedUrl::from_file_path(fixture(FILE_B).canonicalize()?)?;
    // let uri_c = NormalizedUrl::from_file_path(fixture(FILE_C).canonicalize()?)?;
    let edit = client
        .request_rename(uri_b.clone().raw(), 2, 1, "y")?
        .unwrap();
    assert_eq!(edit.changes.as_ref().unwrap().iter().count(), 2);
    for (_, change) in edit.changes.unwrap() {
        assert_eq!(change.len(), 1);
    }
    client.notify_save(uri_b.clone().raw())?;
    client.wait_diagnostics()?;
    let edit = client
        .request_rename(uri_b.clone().raw(), 4, 14, "b")?
        .unwrap();
    assert_eq!(edit.changes.as_ref().unwrap().iter().count(), 2);
    for (uri, change) in edit.changes.unwrap() {
        if uri.as_str().ends_with("b.er") {
            assert_eq!(change.len(), 2);
        } else {
            assert_eq!(change.len(), 1); // c.er
        }
    }
    Ok(())
}

#[test]
fn test_signature_help() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    client.notify_change(uri.clone().raw(), add_char(2, 0, "assert"))?;
    client.notify_change(uri.clone().raw(), add_char(2, 6, "("))?;
    let help = client
        .request_signature_help(uri.raw(), 2, 7, "(")?
        .unwrap();
    assert_eq!(help.signatures.len(), 1);
    let sig = &help.signatures[0];
    assert_eq!(sig.label, "::assert: (test: Bool, msg := Str) -> NoneType");
    assert_eq!(sig.active_parameter, Some(0));
    Ok(())
}

/// After a restart the request channels, the dispatcher and the worker pool are
/// new ones; requests must keep being answered through them.
#[test]
#[exec_new_thread]
fn test_restart() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    assert!(client.request_hover(uri.clone().raw(), 1, 4)?.is_some());
    client.server.restart();
    // the module cache is cleared by the restart; the file is checked again on open
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    assert!(client.request_hover(uri.raw(), 1, 4)?.is_some());
    Ok(())
}

#[test]
#[exec_new_thread]
fn test_multiple_restarts() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    for i in 0..3 {
        client.notify_open(&fixture(FILE_A).to_string_lossy())?;
        assert!(
            client.request_hover(uri.clone().raw(), 1, 4)?.is_some(),
            "hover should work before restart {i}"
        );
        client.server.restart();
    }
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    assert!(
        client.request_hover(uri.raw(), 1, 4)?.is_some(),
        "hover should work after the restarts"
    );
    Ok(())
}

#[test]
fn test_hover() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let hover = client.request_hover(uri.raw(), 1, 4)?.unwrap();
    let HoverContents::Array(contents) = hover.contents else {
        todo!()
    };
    assert_eq!(contents.len(), 2);
    let MarkedString::LanguageString(content) = &contents[0] else {
        todo!()
    };
    let value = content.value.replace('\\', "/");
    assert!(value.ends_with("tests/a.er, line 1\nx = 1"), "{value}");
    let MarkedString::LanguageString(content) = &contents[1] else {
        todo!()
    };
    assert_eq!(content.value, "x: {1}");
    Ok(())
}

#[test]
#[exec_new_thread]
fn test_references() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let locations = client.request_references(uri.raw(), 1, 4)?.unwrap();
    assert_eq!(locations.len(), 1);
    assert_eq!(&locations[0].range, &oneline_range(1, 4, 5));
    client.notify_open(&fixture(FILE_C).to_string_lossy())?;
    client.notify_open(&fixture(FILE_B).to_string_lossy())?;
    let uri_b = NormalizedUrl::from_file_path(fixture(FILE_B).canonicalize()?)?;
    let uri_c = NormalizedUrl::from_file_path(fixture(FILE_C).canonicalize()?)?;
    let locations = client.request_references(uri_b.raw(), 0, 2)?.unwrap();
    assert_eq!(locations.len(), 1);
    assert_eq!(NormalizedUrl::new(locations[0].uri.clone()), uri_c);
    Ok(())
}

/// `textDocument/prepareRename` returns the span of a renameable symbol and
/// `null` for a position that is not a user-defined symbol.
#[test]
#[exec_new_thread]
fn test_prepare_rename() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_PREPARE_RENAME).canonicalize()?)?;
    client.notify_open(&fixture(FILE_PREPARE_RENAME).to_string_lossy())?;
    // `x` defined on line 0 is renameable
    let params = TextDocumentPositionParams {
        text_document: TextDocumentIdentifier::new(uri.clone().raw()),
        position: Position::new(0, 0),
    };
    let resp = client.request::<PrepareRenameRequest>(params)?;
    let Some(PrepareRenameResponse::RangeWithPlaceholder { range, placeholder }) = resp else {
        return Err(format!("expected RangeWithPlaceholder, got {resp:?}").into());
    };
    assert_eq!(placeholder, "x");
    assert_eq!(range, oneline_range(0, 0, 1));
    // the builtin `abs` (line 1, col 4) cannot be renamed
    let params = TextDocumentPositionParams {
        text_document: TextDocumentIdentifier::new(uri.raw()),
        position: Position::new(1, 4),
    };
    let resp = client.request::<PrepareRenameRequest>(params)?;
    assert!(resp.is_none(), "a builtin must not be renameable: {resp:?}");
    Ok(())
}

#[test]
fn test_goto_definition() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let Some(GotoDefinitionResponse::Scalar(location)) =
        client.request_goto_definition(uri.raw(), 1, 4)?
    else {
        todo!()
    };
    assert_eq!(&location.range, &oneline_range(0, 0, 1));
    Ok(())
}

/// Regression: the HIR visitor must descend into `[elem; len]` (`ListWithLength`),
/// otherwise hover / goto-definition / references on `m` and `n` inside `a = [m; n]`
/// return nothing.
#[test]
#[exec_new_thread]
fn test_goto_definition_in_list_with_length() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_WITH_LENGTH).canonicalize()?)?;
    client.notify_open(&fixture(FILE_WITH_LENGTH).to_string_lossy())?;
    // `m` (the element) used in `a = [m; n]` -> definition at line 0
    let Some(GotoDefinitionResponse::Scalar(location)) =
        client.request_goto_definition(uri.clone().raw(), 2, 5)?
    else {
        return Err("no definition found for `m` in `[m; n]`".into());
    };
    assert_eq!(&location.range, &oneline_range(0, 0, 1));
    // `n` (the length) used in `a = [m; n]` -> definition at line 1
    let Some(GotoDefinitionResponse::Scalar(location)) =
        client.request_goto_definition(uri.raw(), 2, 8)?
    else {
        return Err("no definition found for `n` in `[m; n]`".into());
    };
    assert_eq!(&location.range, &oneline_range(1, 0, 1));
    Ok(())
}

#[test]
#[exec_new_thread]
fn test_folding_range() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_IMPORTS).canonicalize()?)?;
    client.notify_open(&fixture(FILE_IMPORTS).to_string_lossy())?;
    let ranges = client.request_folding_range(uri.raw())?.unwrap();
    assert_eq!(ranges.len(), 1);
    assert_eq!(
        &ranges[0],
        &FoldingRange {
            start_line: 0,
            start_character: Some(0),
            end_line: 3,
            end_character: Some(22),
            kind: Some(FoldingRangeKind::Imports),
        }
    );
    Ok(())
}

#[test]
fn test_document_symbol() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let Some(DocumentSymbolResponse::Nested(symbols)) =
        client.request_document_symbols(uri.raw())?
    else {
        todo!()
    };
    assert_eq!(symbols.len(), 2);
    assert_eq!(&symbols[0].name, "x");
    Ok(())
}

/// `textDocument/didClose` must be handled (it was previously unhandled despite
/// `open_close: Some(true)`): the document is dropped from the cache and its
/// diagnostics are cleared.
#[test]
#[exec_new_thread]
fn test_did_close() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.wait_messages(3)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    client.wait_messages(6)?;
    client.responses.clear();
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_close(uri.clone().raw())?;
    let diags = client.wait_diagnostics()?;
    assert_eq!(NormalizedUrl::new(diags.uri), uri);
    assert!(diags.diagnostics.is_empty(), "{:?}", diags.diagnostics);
    Ok(())
}

/// Code lens shows the subclass count above a class that is inherited from
/// (`send_class_inherits_lens` previously always returned an empty list).
/// `textDocument/implementation` lists the classes that implement a trait /
/// inherit a class (it previously only redirected to the definition).
/// Call hierarchy outgoing calls must populate `from_ranges` (the call sites),
/// which were previously always empty.
#[test]
#[exec_new_thread]
fn test_call_hierarchy_outgoing() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_CALL_HIERARCHY).canonicalize()?)?;
    client.notify_open(&fixture(FILE_CALL_HIERARCHY).to_string_lossy())?;
    // prepare on `g` (line 1, col 0), which calls `f`
    let prep = CallHierarchyPrepareParams {
        text_document_position_params: TextDocumentPositionParams {
            text_document: TextDocumentIdentifier::new(uri.raw()),
            position: Position::new(1, 0),
        },
        work_done_progress_params: Default::default(),
    };
    let items = client.request::<CallHierarchyPrepare>(prep)?.unwrap();
    let item = items
        .into_iter()
        .next()
        .ok_or("no call hierarchy item for `g`")?;
    let out = CallHierarchyOutgoingCallsParams {
        item,
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    };
    let calls = client.request::<CallHierarchyOutgoingCalls>(out)?.unwrap();
    let f_call = calls
        .iter()
        .find(|c| c.to.name == "f")
        .ok_or("`g` should have an outgoing call to `f`")?;
    assert!(
        !f_call.from_ranges.is_empty(),
        "from_ranges must contain the call site: {f_call:?}"
    );
    Ok(())
}

#[test]
#[exec_new_thread]
fn test_goto_implementation() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_INHERIT_LENS).canonicalize()?)?;
    client.notify_open(&fixture(FILE_INHERIT_LENS).to_string_lossy())?;
    // `C` (defined on line 1) is inherited by exactly one subclass `D`
    let params = GotoImplementationParams {
        text_document_position_params: TextDocumentPositionParams {
            text_document: TextDocumentIdentifier::new(uri.raw()),
            position: Position::new(1, 0),
        },
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    };
    let resp = client.request::<GotoImplementation>(params)?;
    let Some(GotoDefinitionResponse::Array(locations)) = resp else {
        return Err(format!("expected Array of implementations, got {resp:?}").into());
    };
    assert_eq!(locations.len(), 1, "{locations:?}");
    Ok(())
}

/// Type hierarchy: `D = Inherit C` → C's subtypes include D, D's supertypes include C.
#[test]
#[exec_new_thread]
fn test_type_hierarchy() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_INHERIT_LENS).canonicalize()?)?;
    client.notify_open(&fixture(FILE_INHERIT_LENS).to_string_lossy())?;

    let c = client
        .request::<TypeHierarchyPrepare>(TypeHierarchyPrepareParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier::new(uri.clone().raw()),
                position: Position::new(1, 0),
            },
            work_done_progress_params: Default::default(),
        })?
        .ok_or("prepareTypeHierarchy for C returned None")?
        .into_iter()
        .next()
        .ok_or("prepareTypeHierarchy for C returned no items")?;
    assert_eq!(c.name, "C", "{c:?}");

    let d = client
        .request::<TypeHierarchyPrepare>(TypeHierarchyPrepareParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier::new(uri.clone().raw()),
                position: Position::new(5, 0),
            },
            work_done_progress_params: Default::default(),
        })?
        .ok_or("prepareTypeHierarchy for D returned None")?
        .into_iter()
        .next()
        .ok_or("prepareTypeHierarchy for D returned no items")?;
    assert_eq!(d.name, "D", "{d:?}");

    let subtypes = client
        .request::<TypeHierarchySubtypes>(TypeHierarchySubtypesParams {
            item: c,
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })?
        .unwrap_or_default();
    assert!(
        subtypes.iter().any(|item| item.name == "D"),
        "C's subtypes should include D: {subtypes:?}"
    );

    let supertypes = client
        .request::<TypeHierarchySupertypes>(TypeHierarchySupertypesParams {
            item: d,
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })?
        .unwrap_or_default();
    assert!(
        supertypes.iter().any(|item| item.name == "C"),
        "D's supertypes should include C: {supertypes:?}"
    );
    Ok(())
}

#[test]
#[exec_new_thread]
fn test_code_lens_inherits() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_INHERIT_LENS).canonicalize()?)?;
    client.notify_open(&fixture(FILE_INHERIT_LENS).to_string_lossy())?;
    let lenses = client.request_code_lens(uri.raw())?.unwrap();
    // class `C` is inherited by exactly one subclass `D`
    assert!(
        lenses.iter().any(|l| l
            .command
            .as_ref()
            .is_some_and(|c| c.title == "1 subclasses")),
        "expected a '1 subclasses' lens, got {lenses:?}"
    );
    Ok(())
}

#[test]
fn test_inlay_hint() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let hints = client.request_inlay_hint(uri.raw())?.unwrap();
    assert_eq!(hints.len(), 2);
    let InlayHintLabel::String(label) = &hints[0].label else {
        todo!()
    };
    assert_eq!(label, ": Nat");
    let InlayHintLabel::String(label) = &hints[1].label else {
        todo!()
    };
    // `x + 1` (x: {1}) is a Nat; singleton refinements are stripped for display
    assert_eq!(label, ": Nat");
    Ok(())
}

#[test]
fn test_inlay_hint_derefines_singletons() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_INLAY_HINT).canonicalize()?)?;
    client.notify_open(&fixture(FILE_INLAY_HINT).to_string_lossy())?;
    let hints = client.request_inlay_hint(uri.raw())?.unwrap();
    let labels: Vec<String> = hints
        .iter()
        .filter_map(|h| match &h.label {
            InlayHintLabel::String(s) => Some(s.clone()),
            _ => None,
        })
        .collect();
    assert!(
        labels.iter().any(|l| l == ": List(Str, 3)"),
        "expected list type hint, got {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l == ": Str"),
        "expected element type hint, got {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l == ": Nat!"),
        "expected mutable nat type hint, got {labels:?}"
    );
    assert!(
        labels.iter().all(|l| !l.contains("Good morning")
            && !l.contains("Hello")
            && !l.contains("Good evening")),
        "inlay hints must not repeat source values, got {labels:?}"
    );
    Ok(())
}

#[test]
#[exec_new_thread]
fn test_dependents_check() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.wait_messages(3)?;
    client.notify_open(&fixture(FILE_B).to_string_lossy())?;
    client.wait_messages(6)?;
    client.notify_open(&fixture(FILE_C).to_string_lossy())?;
    client.wait_messages(6)?;
    let uri_b = NormalizedUrl::from_file_path(fixture(FILE_B).canonicalize()?)?;
    let uri_c = NormalizedUrl::from_file_path(fixture(FILE_C).canonicalize()?)?;
    // delete b.er:3, causing an error in c.er
    client.notify_change(uri_b.clone().raw(), delete_line(2))?;
    client.wait_messages(2)?;
    client.responses.clear();
    client.notify_save(uri_b.clone().raw())?;
    let b_diags = wait_diagnostics_for(&mut client, &uri_b)?;
    assert!(b_diags.diagnostics.is_empty(), "{:?}", b_diags.diagnostics);
    let c_diags = wait_nonempty_diagnostics_for(&mut client, &uri_c)?;
    assert_eq!(
        c_diags.diagnostics.len(),
        1,
        "{:?} / {:?}",
        b_diags.diagnostics,
        c_diags.diagnostics
    );
    assert_eq!(
        c_diags.diagnostics[0].severity,
        Some(DiagnosticSeverity::ERROR)
    );
    // insert invalid code to b.er:8, causing a syntax error in b.er but not c.er
    client.notify_change(uri_b.clone().raw(), add_char(7, 0, "a.\n"))?;
    client.wait_messages(1)?;
    client.responses.clear();
    client.notify_save(uri_b.clone().raw())?;
    let b_diags = wait_nonempty_diagnostics_for(&mut client, &uri_b)?;
    assert_eq!(b_diags.diagnostics.len(), 1, "{:?}", b_diags.diagnostics,);
    let c_diags = wait_diagnostics_for(&mut client, &uri_c)?;
    assert!(
        c_diags
            .diagnostics
            .iter()
            .all(|diag| !diag.message.contains("expected: Indent, got: EOF"))
    );
    Ok(())
}

#[test]
fn test_fix_error() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&fixture(FILE_INVALID_SYNTAX).to_string_lossy())?;
    let diags = client.wait_diagnostics()?;
    assert_eq!(diags.diagnostics.len(), 1);
    assert_eq!(
        diags.diagnostics[0].severity,
        Some(DiagnosticSeverity::ERROR)
    );
    let uri = NormalizedUrl::from_file_path(fixture(FILE_INVALID_SYNTAX).canonicalize()?)?;
    client.notify_change(uri.clone().raw(), add_char(0, 10, " 1"))?;
    client.notify_save(uri.clone().raw())?;
    let diags = client.wait_diagnostics()?;
    assert_eq!(diags.diagnostics.len(), 0);
    Ok(())
}

fn formatting_params(uri: lsp_types::Url) -> DocumentFormattingParams {
    DocumentFormattingParams {
        text_document: TextDocumentIdentifier::new(uri),
        options: FormattingOptions {
            tab_size: 4,
            insert_spaces: true,
            ..FormattingOptions::default()
        },
        work_done_progress_params: Default::default(),
    }
}

/// `textDocument/formatting` answers from the buffer, without type checking,
/// so it must work on a file that was only just changed and never saved.
#[test]
fn test_formatting() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;

    let edits = client.request::<Formatting>(formatting_params(uri.clone().raw()))?;
    assert_eq!(
        edits,
        Some(vec![]),
        "an already-formatted file needs no edits"
    );

    // `x = 1` -> `x =   1`, in the buffer only
    client.notify_change(uri.clone().raw(), add_char(0, 3, "  "))?;
    let edits = client
        .request::<Formatting>(formatting_params(uri.raw()))?
        .unwrap();
    assert_eq!(edits.len(), 1, "the whole document is replaced at once");
    assert_eq!(edits[0].new_text, "x = 1\n_ = x + 1\n");
    assert_eq!(edits[0].range.start, Position::new(0, 0));
    assert_eq!(
        edits[0].range.end,
        Position::new(2, 0),
        "past the last line"
    );
    Ok(())
}

fn formatting_options() -> FormattingOptions {
    FormattingOptions {
        tab_size: 4,
        insert_spaces: true,
        ..FormattingOptions::default()
    }
}

fn range_formatting_params(uri: lsp_types::Url, range: Range) -> DocumentRangeFormattingParams {
    DocumentRangeFormattingParams {
        text_document: TextDocumentIdentifier::new(uri),
        range,
        options: formatting_options(),
        work_done_progress_params: Default::default(),
    }
}

fn goto_params(uri: lsp_types::Url, line: u32, col: u32) -> GotoDefinitionParams {
    GotoDefinitionParams {
        text_document_position_params: TextDocumentPositionParams {
            text_document: TextDocumentIdentifier::new(uri),
            position: Position::new(line, col),
        },
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    }
}

/// `textDocument/rangeFormatting` must rewrite only a change that sits inside
/// the selection. A selection that does not contain the change is left alone.
#[test]
fn test_range_formatting() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;

    // `x = 1` -> `x =   1`, in the buffer only
    client.notify_change(uri.clone().raw(), add_char(0, 3, "  "))?;
    let first_line = Range {
        start: Position::new(0, 0),
        end: Position::new(1, 0),
    };
    let edits = client
        .request::<RangeFormatting>(range_formatting_params(uri.clone().raw(), first_line))?
        .unwrap();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].new_text, "x = 1\n");
    assert_eq!(edits[0].range, first_line);

    let second_line = Range {
        start: Position::new(1, 0),
        end: Position::new(2, 0),
    };
    let edits = client
        .request::<RangeFormatting>(range_formatting_params(uri.raw(), second_line))?
        .unwrap();
    assert!(
        edits.is_empty(),
        "a selection that does not contain the change must not be rewritten: {edits:?}"
    );
    Ok(())
}

/// `textDocument/declaration` jumps to the binding and does not follow an
/// import the way `textDocument/definition` does.
#[test]
#[exec_new_thread]
fn test_goto_declaration() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let Some(GotoDefinitionResponse::Scalar(location)) =
        client.request::<GotoDeclaration>(goto_params(uri.clone().raw(), 1, 4))?
    else {
        return Err("no declaration found for `x`".into());
    };
    assert_eq!(&location.range, &oneline_range(0, 0, 1));

    let uri = NormalizedUrl::from_file_path(fixture(FILE_IMPORTS).canonicalize()?)?;
    client.notify_open(&fixture(FILE_IMPORTS).to_string_lossy())?;
    // `glob` on the import line: declaration stays on the binding.
    let Some(GotoDefinitionResponse::Scalar(declaration)) =
        client.request::<GotoDeclaration>(goto_params(uri.clone().raw(), 0, 0))?
    else {
        return Err("no declaration found for imported `glob`".into());
    };
    assert_eq!(&declaration.range, &oneline_range(0, 0, 4));
    let Some(GotoDefinitionResponse::Scalar(definition)) =
        client.request_goto_definition(uri.raw(), 0, 0)?
    else {
        return Err("no definition found for imported `glob`".into());
    };
    assert_ne!(
        &definition, &declaration,
        "definition should follow the import; declaration stays on the binding"
    );
    Ok(())
}

/// Folding covers functions and method blocks, not only consecutive imports.
#[test]
#[exec_new_thread]
fn test_folding_range_blocks() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_FOLD).canonicalize()?)?;
    client.notify_open(&fixture(FILE_FOLD).to_string_lossy())?;
    let ranges = client.request_folding_range(uri.raw())?.unwrap();
    assert!(
        ranges.iter().any(|r| {
            r.kind == Some(FoldingRangeKind::Region) && r.start_line == 0 && r.end_line >= 2
        }),
        "function `f` should fold: {ranges:?}"
    );
    assert!(
        ranges.iter().any(|r| {
            r.kind == Some(FoldingRangeKind::Region)
                && r.start_line >= 4
                && r.end_line > r.start_line
        }),
        "methods of `C` should fold: {ranges:?}"
    );
    let mut spans: Vec<_> = ranges.iter().map(|r| (r.start_line, r.end_line)).collect();
    let before = spans.len();
    spans.sort_unstable();
    spans.dedup();
    assert_eq!(
        spans.len(),
        before,
        "a client draws one fold marker per range, so coincident ones \
         (a def and the call that is its whole body) must not both be sent: {ranges:?}"
    );
    Ok(())
}

/// `erg.eliminate_unused_vars` sends `workspace/applyEdit`: drop unused defs
/// and rename unused parameters to `_`.
#[test]
#[exec_new_thread]
fn test_eliminate_unused_vars() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_UNUSED_VARS).canonicalize()?)?;
    client.notify_open(&fixture(FILE_UNUSED_VARS).to_string_lossy())?;
    client.request::<ExecuteCommand>(ExecuteCommandParams {
        command: "erg.eliminate_unused_vars".to_string(),
        arguments: vec![serde_json::to_value(uri.clone().raw())?],
        work_done_progress_params: Default::default(),
    })?;
    let apply = client
        .responses
        .iter()
        .find(|msg| msg.get("method").and_then(|m| m.as_str()) == Some("workspace/applyEdit"))
        .ok_or("server did not send workspace/applyEdit")?;
    let params: ApplyWorkspaceEditParams = serde_json::from_value(apply["params"].clone())?;
    let edits = params
        .edit
        .changes
        .as_ref()
        .and_then(|c| c.get(&uri.raw()))
        .ok_or("no text edits for unused_vars.er")?;
    assert!(
        edits
            .iter()
            .any(|e| e.new_text.is_empty() && e.range.start.line == 0),
        "unused `foo` should be deleted: {edits:?}"
    );
    assert!(
        edits
            .iter()
            .any(|e| e.new_text == "_" && e.range.start.line == 1),
        "unused parameter `i` should become `_`: {edits:?}"
    );
    Ok(())
}

fn code_action_titled(
    client: &mut molc::FakeClient<Server>,
    uri: &NormalizedUrl,
    line: u32,
    col: u32,
    title: &str,
) -> Result<lsp_types::CodeAction, Box<dyn std::error::Error>> {
    let actions = client
        .request_code_action(uri.clone().raw(), line, col)?
        .ok_or("no code actions")?;
    actions
        .into_iter()
        .find_map(|action| match action {
            CodeActionOrCommand::CodeAction(action) if action.title == title => Some(action),
            _ => None,
        })
        .ok_or_else(|| format!("`{title}` was not offered").into())
}

/// `Inline variable` deletes the definition and writes its body at every use.
///
/// Every step of that resolve used to `unwrap`. It runs on the
/// code-action-resolve worker, which `start_service` never restarts, so one
/// definition it could not read would have silenced code actions for the rest
/// of the session.
#[test]
#[exec_new_thread]
fn test_code_action_inline_variable() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_INLINE_VAR).canonicalize()?)?;
    client.notify_open(&fixture(FILE_INLINE_VAR).to_string_lossy())?;
    let action = code_action_titled(&mut client, &uri, 0, 0, "Inline variable")?;
    assert!(action.edit.is_none(), "the edit comes from resolve");
    let resolved = client.request_code_action_resolve(action)?;
    let changes = resolved
        .edit
        .and_then(|edit| edit.changes)
        .ok_or("resolve produced no edit")?;
    let edits = changes
        .get(&uri.raw())
        .ok_or("no edits for inline_var.er")?;
    assert!(
        edits
            .iter()
            .any(|e| e.new_text.is_empty() && e.range.start.line == 0),
        "the definition should be deleted: {edits:?}"
    );
    assert!(
        edits
            .iter()
            .any(|e| e.new_text == "1" && e.range.start.line == 1),
        "the use of `x` should become its body: {edits:?}"
    );
    Ok(())
}

/// `request_code_action` only sends a zero-width cursor, which is not a
/// selection; the extract actions need a real range.
fn code_action_over(
    client: &mut molc::FakeClient<Server>,
    uri: &NormalizedUrl,
    range: Range,
    title: &str,
) -> Result<lsp_types::CodeAction, Box<dyn std::error::Error>> {
    let params = CodeActionParams {
        text_document: TextDocumentIdentifier::new(uri.clone().raw()),
        range,
        context: CodeActionContext {
            diagnostics: vec![],
            only: None,
        },
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    };
    let actions = client
        .request::<CodeActionRequest>(params)?
        .ok_or("no code actions")?;
    actions
        .into_iter()
        .find_map(|action| match action {
            CodeActionOrCommand::CodeAction(action) if action.title == title => Some(action),
            _ => None,
        })
        .ok_or_else(|| format!("`{title}` was not offered").into())
}

fn resolved_edits(
    client: &mut molc::FakeClient<Server>,
    uri: &NormalizedUrl,
    action: lsp_types::CodeAction,
) -> Result<Vec<TextEdit>, Box<dyn std::error::Error>> {
    let resolved = client.request_code_action_resolve(action)?;
    let changes = resolved
        .edit
        .and_then(|edit| edit.changes)
        .ok_or("resolve produced no edit")?;
    changes
        .get(&uri.clone().raw())
        .cloned()
        .ok_or_else(|| format!("no edits for {uri}").into())
}

/// `Extract into function` carries the request in `data` and reads the selected
/// source back out of the file cache on resolve.
#[test]
#[exec_new_thread]
fn test_code_action_extract_into_function() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_INLINE_VAR).canonicalize()?)?;
    client.notify_open(&fixture(FILE_INLINE_VAR).to_string_lossy())?;
    // select `x + 1` on the second line
    let selected = Range::new(Position::new(1, 4), Position::new(1, 9));
    let action = code_action_over(&mut client, &uri, selected, "Extract into function")?;
    assert!(action.data.is_some(), "resolve needs the request back");
    let edits = resolved_edits(&mut client, &uri, action)?;
    assert!(
        edits.iter().any(|e| e.new_text.contains("new_func")),
        "the extracted function should be introduced: {edits:?}"
    );
    assert!(
        edits.iter().any(|e| e.range == selected),
        "the selection itself should be replaced: {edits:?}"
    );
    Ok(())
}

/// Only the selection is extracted, even when it repeats earlier on the line.
///
/// The indent was found by stripping the selection off the line's start, with
/// `trim_end_matches` -- which strips *every* trailing repetition. Selecting the
/// second `x` of `    xx` left `    `, which reads as "the selection is the
/// whole indented line", so the extract swallowed `xx` and the indent with it.
#[test]
#[exec_new_thread]
fn test_code_action_extract_takes_only_the_selection() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_EXTRACT).canonicalize()?)?;
    client.notify_open(&fixture(FILE_EXTRACT).to_string_lossy())?;
    // the second `x` of `    xx`
    let selected = Range::new(Position::new(2, 5), Position::new(2, 6));
    let action = code_action_over(&mut client, &uri, selected, "Extract into function")?;
    let edits = resolved_edits(&mut client, &uri, action)?;
    assert!(
        edits.iter().any(|e| e.range == selected),
        "the replacement must cover the selection, not the whole line: {edits:?}"
    );
    let extracted = edits
        .iter()
        .find(|e| e.new_text.contains("new_func() ="))
        .ok_or("no extracted function")?;
    assert!(
        !extracted.new_text.contains("xx"),
        "only the selected `x` belongs in the function: {:?}",
        extracted.new_text
    );
    Ok(())
}

/// Rewriting every open buffer is too much to infer from a bare invocation:
/// without a target the command must do nothing.
#[test]
fn test_eliminate_unused_vars_needs_a_target() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&fixture(FILE_UNUSED_VARS).to_string_lossy())?;
    client.request::<ExecuteCommand>(ExecuteCommandParams {
        command: "erg.eliminate_unused_vars".to_string(),
        arguments: vec![],
        work_done_progress_params: Default::default(),
    })?;
    assert!(
        !client
            .responses
            .iter()
            .any(|msg| msg.get("method").and_then(|m| m.as_str()) == Some("workspace/applyEdit")),
        "an argument-less invocation must not rewrite anything"
    );
    Ok(())
}

/// Completion is suppressed inside `#[ ]#` block comments and `'''` doc comments.
#[test]
fn test_completion_in_multiline_comment() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_COMMENTS).canonicalize()?)?;
    client.notify_open(&fixture(FILE_COMMENTS).to_string_lossy())?;
    let inside_block = client.request_completion(uri.clone().raw(), 2, 0, "h")?;
    assert!(
        inside_block.is_none()
            || inside_block
                .as_ref()
                .is_some_and(|r| matches!(r, CompletionResponse::Array(a) if a.is_empty())),
        "completion inside #[ ]# must be suppressed: {inside_block:?}"
    );
    let inside_doc = client.request_completion(uri.raw(), 5, 0, "d")?;
    assert!(
        inside_doc.is_none()
            || inside_doc
                .as_ref()
                .is_some_and(|r| matches!(r, CompletionResponse::Array(a) if a.is_empty())),
        "completion inside ''' must be suppressed: {inside_doc:?}"
    );
    Ok(())
}

/// `id|` (type application) shows quantified type parameters.
#[test]
#[exec_new_thread]
fn test_signature_help_vbar() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_QUANTIFIED).canonicalize()?)?;
    client.notify_open(&fixture(FILE_QUANTIFIED).to_string_lossy())?;
    client.notify_change(uri.clone().raw(), add_char(1, 6, "|"))?;
    let help = client
        .request_signature_help(uri.clone().raw(), 1, 7, "|")?
        .ok_or("no signature help for type application")?;
    assert_eq!(help.signatures.len(), 1);
    let sig = &help.signatures[0];
    assert!(
        sig.label.contains('|') && sig.label.contains('T'),
        "expected type-parameter signature, got {}",
        sig.label
    );
    assert_eq!(sig.active_parameter, Some(0));

    client.notify_change(uri.clone().raw(), add_char(1, 7, "T"))?;
    client.notify_change(uri.clone().raw(), add_char(1, 8, ","))?;
    let help = client
        .request_signature_help(uri.raw(), 1, 9, ",")?
        .ok_or("type-application help disappeared after `,`")?;
    assert!(
        help.signatures[0].label.contains('|'),
        "expected type-parameter signature after comma, got {}",
        help.signatures[0].label
    );
    Ok(())
}

/// Workspace symbols report the containing module or class.
#[test]
#[exec_new_thread]
fn test_workspace_symbol_container_name() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    // Not a copy: the request is about the files in the directory of the project.
    // This test does not change the file, and the others use copies.
    client.notify_open(FILE_INHERIT_LENS)?;
    let symbols = client
        .request::<WorkspaceSymbol>(WorkspaceSymbolParams {
            query: String::new(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })?
        .ok_or("no workspace symbols")?;
    let class = symbols
        .iter()
        .find(|s| s.name == "C")
        .ok_or_else(|| format!("C not found: {symbols:?}"))?;
    assert!(
        class
            .container_name
            .as_deref()
            .is_some_and(|n| n.contains("inherit_lens")),
        "class C should be contained by the module, got {:?}",
        class.container_name
    );
    let method = symbols
        .iter()
        .find(|s| s.name == "new")
        .ok_or_else(|| format!("method new not found: {symbols:?}"))?;
    assert_eq!(method.container_name.as_deref(), Some("C"));
    Ok(())
}

/// Renaming `sub/mod.er` rewrites `import "sub/mod"`, not a same-named sibling.
#[test]
#[exec_new_thread]
fn test_will_rename_multipath_import() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&fixture(FILE_MULTI_IMPORT).to_string_lossy())?;
    client.notify_open(&fixture(FILE_SUB_MOD).to_string_lossy())?;
    let old = NormalizedUrl::from_file_path(fixture(FILE_SUB_MOD).canonicalize()?)?;
    let mut new_path = fixture(FILE_SUB_MOD).canonicalize()?;
    new_path.set_file_name("renamed.er");
    let new = NormalizedUrl::from_file_path(&new_path)?;
    let importer = NormalizedUrl::from_file_path(fixture(FILE_MULTI_IMPORT).canonicalize()?)?;
    let importer_uri = importer.raw();
    let edit = client
        .request::<WillRenameFiles>(RenameFilesParams {
            files: vec![FileRename {
                old_uri: old.raw().to_string(),
                new_uri: new.raw().to_string(),
            }],
        })?
        .ok_or("willRenameFiles returned null")?;
    let rewritten = match &edit.document_changes {
        Some(DocumentChanges::Operations(ops)) => ops.iter().any(|op| match op {
            lsp_types::DocumentChangeOperation::Edit(td) => edit_rewrites_import(td, &importer_uri),
            _ => false,
        }),
        Some(DocumentChanges::Edits(edits)) => edits
            .iter()
            .any(|td| edit_rewrites_import(td, &importer_uri)),
        None => false,
    };
    assert!(
        rewritten,
        "import \"sub/mod\" should become \"sub/renamed\": {edit:?}"
    );
    Ok(())
}

fn edit_rewrites_import(td: &lsp_types::TextDocumentEdit, importer: &lsp_types::Url) -> bool {
    td.text_document.uri == *importer
        && td.edits.iter().any(|e| match e {
            lsp_types::OneOf::Left(te) => te.new_text.contains("sub/renamed"),
            lsp_types::OneOf::Right(ann) => ann.text_edit.new_text.contains("sub/renamed"),
        })
}

#[test]
fn test_cancel_request() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let _ = client.wait_diagnostics()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    const ID: i64 = 9999;
    // Mark cancelled before the worker registers the request so the response
    // is deterministically `-32800` (no race with a finished handler).
    client.server.dispatch(json!({
        "jsonrpc": "2.0",
        "method": "$/cancelRequest",
        "params": { "id": ID },
    }))?;
    client.server.dispatch(json!({
        "jsonrpc": "2.0",
        "id": ID,
        "method": "textDocument/hover",
        "params": {
            "textDocument": { "uri": uri.raw() },
            "position": { "line": 0, "character": 0 }
        }
    }))?;
    for _ in 0..80 {
        client.wait_messages(1)?;
        if let Some(msg) = client
            .responses
            .iter()
            .rev()
            .find(|m| m.get("id") == Some(&json!(ID)))
        {
            assert_eq!(
                msg["error"]["code"].as_i64(),
                Some(-32800),
                "expected RequestCancelled: {msg}"
            );
            return Ok(());
        }
    }
    Err("no response for cancelled hover".into())
}

fn pos_params(uri: lsp_types::Url, line: u32, col: u32) -> TextDocumentPositionParams {
    TextDocumentPositionParams {
        text_document: TextDocumentIdentifier::new(uri),
        position: Position::new(line, col),
    }
}

/// `workspace/didChangeWatchedFiles` for a deleted file clears its diagnostics
/// the same way `textDocument/didClose` does.
#[test]
#[exec_new_thread]
fn test_did_change_watched_files_deleted() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.wait_messages(3)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    client.wait_messages(6)?;
    client.responses.clear();
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify::<DidChangeWatchedFiles>(DidChangeWatchedFilesParams {
        changes: vec![FileEvent::new(uri.clone().raw(), FileChangeType::DELETED)],
    })?;
    let diags = client.wait_diagnostics()?;
    assert_eq!(NormalizedUrl::new(diags.uri), uri);
    assert!(diags.diagnostics.is_empty(), "{:?}", diags.diagnostics);
    Ok(())
}

/// The module graph keeps the import of a file that is gone. Checking the importer
/// again must report the import, not panic (the message loop would die with it).
#[test]
#[exec_new_thread]
fn test_imported_file_deleted() -> Result<(), Box<dyn std::error::Error>> {
    let importer = fixture("tests/importer.er");
    let imported = fixture("tests/imported.er");
    std::fs::write(&imported, ".x = 1\n")?;
    std::fs::write(
        &importer,
        "imported = import \"imported\"\n_ = imported.x\n",
    )?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.wait_messages(3)?;
    let uri = NormalizedUrl::from_file_path(importer.canonicalize()?)?;
    let imported_uri = NormalizedUrl::from_file_path(imported.canonicalize()?)?;
    client.notify_open(&importer.to_string_lossy())?;
    let diags = wait_diagnostics_for(&mut client, &uri)?;
    assert!(diags.diagnostics.is_empty(), "{:?}", diags.diagnostics);
    std::fs::remove_file(&imported)?;
    client.notify::<DidChangeWatchedFiles>(DidChangeWatchedFilesParams {
        changes: vec![FileEvent::new(imported_uri.raw(), FileChangeType::DELETED)],
    })?;
    let diags = wait_nonempty_diagnostics_for(&mut client, &uri)?;
    assert!(
        diags.diagnostics[0].message.contains("imported"),
        "{:?}",
        diags.diagnostics
    );
    Ok(())
}

/// `workspace/didChangeConfiguration` is accepted (feature flags are applied
/// on the server; see `settings_tests` for the parsed values).
#[test]
fn test_did_change_configuration() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify::<DidChangeConfiguration>(DidChangeConfigurationParams {
        settings: json!({ "els": { "disable": ["hover"], "enable": ["lint"], "indent": 2 } }),
    })?;
    Ok(())
}

/// The hints of the linter quote the source.
#[cfg(feature = "lint")]
#[test]
#[exec_new_thread]
fn test_lint_hint_quotes_the_source() -> Result<(), Box<dyn std::error::Error>> {
    let (path, uri) = scratch_file("lint_hint.er", "l = [1, 2]\nprint! l[0] * 1\n")?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify::<DidChangeConfiguration>(DidChangeConfigurationParams {
        settings: json!({ "els": { "enable": ["lint"] } }),
    })?;
    client.notify_open(&path.to_string_lossy())?;
    loop {
        let diags = wait_nonempty_diagnostics_for(&mut client, &uri)?;
        if diags
            .diagnostics
            .iter()
            .any(|diag| diag.message.contains("write more succinctly: l[0]"))
        {
            return Ok(());
        }
    }
}

/// Pull diagnostics return the same stored errors as publishDiagnostics, and a
/// matching `previousResultId` comes back as Unchanged.
#[test]
#[exec_new_thread]
fn test_pull_diagnostics() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&fixture(FILE_INVALID_SYNTAX).to_string_lossy())?;
    let published = client.wait_diagnostics()?;
    assert_eq!(published.diagnostics.len(), 1);

    let uri = NormalizedUrl::from_file_path(fixture(FILE_INVALID_SYNTAX).canonicalize()?)?;
    let report = client.request::<DocumentDiagnostic>(DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier::new(uri.clone().raw()),
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    })?;
    let DocumentDiagnosticReport::Full(full) = report else {
        return Err(format!("expected Full report, got {report:?}").into());
    };
    assert_eq!(full.items.len(), 1, "{:?}", full.items);
    assert_eq!(full.items[0].severity, Some(DiagnosticSeverity::ERROR));

    let report = client.request::<DocumentDiagnostic>(DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier::new(uri.clone().raw()),
        identifier: None,
        previous_result_id: full.result_id.clone(),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    })?;
    assert!(
        matches!(report, DocumentDiagnosticReport::Unchanged(_)),
        "{report:?}"
    );

    let ws = client.request::<WorkspaceDiagnostic>(WorkspaceDiagnosticParams {
        identifier: None,
        previous_result_ids: vec![],
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    })?;
    let found = ws.items.iter().any(|item| match item {
        WorkspaceDocumentDiagnosticReport::Full(full) => {
            NormalizedUrl::new(full.uri.clone()) == uri && !full.items.is_empty()
        }
        WorkspaceDocumentDiagnosticReport::Unchanged(_) => false,
    });
    assert!(found, "workspace diagnostic missing {uri}: {:?}", ws.items);
    Ok(())
}

/// A client that pulls diagnostics may ask about a document it never opened,
/// which the push path has therefore never checked.
#[test]
#[exec_new_thread]
fn test_pull_diagnostics_without_opening() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_INVALID_SYNTAX).canonicalize()?)?;
    let report = client.request::<DocumentDiagnostic>(DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier::new(uri.clone().raw()),
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    })?;
    let DocumentDiagnosticReport::Full(full) = report else {
        return Err(format!("expected Full report, got {report:?}").into());
    };
    assert_eq!(
        full.items.len(),
        1,
        "an unopened file must still be checked: {:?}",
        full.items
    );
    Ok(())
}

/// Linked editing ranges cover the definition and every in-file reference.
#[test]
#[exec_new_thread]
fn test_linked_editing_range() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let ranges = client
        .request::<LinkedEditingRange>(LinkedEditingRangeParams {
            text_document_position_params: pos_params(uri.raw(), 1, 4),
            work_done_progress_params: Default::default(),
        })?
        .ok_or("linkedEditingRange returned None")?
        .ranges;
    assert_eq!(ranges.len(), 2, "{ranges:?}");
    assert!(ranges.contains(&oneline_range(0, 0, 1)), "{ranges:?}");
    assert!(ranges.contains(&oneline_range(1, 4, 5)), "{ranges:?}");
    Ok(())
}

/// `textDocument/moniker` returns an `erg` scheme identifier for the symbol.
#[test]
#[exec_new_thread]
fn test_moniker() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    let monikers = client
        .request::<MonikerRequest>(MonikerParams {
            text_document_position_params: pos_params(uri.raw(), 0, 0),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })?
        .ok_or("moniker returned None")?;
    assert_eq!(monikers.len(), 1, "{monikers:?}");
    assert_eq!(monikers[0].scheme, "erg");
    assert!(
        monikers[0].identifier.contains("a.er"),
        "{}",
        monikers[0].identifier
    );
    Ok(())
}

/// `textDocument/onTypeFormatting` after a newline rewrites nearby dirty lines.
#[test]
fn test_on_type_formatting() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_A).canonicalize()?)?;
    client.notify_open(&fixture(FILE_A).to_string_lossy())?;
    client.notify_change(uri.clone().raw(), add_char(0, 3, "  "))?;
    let edits = client
        .request::<OnTypeFormatting>(DocumentOnTypeFormattingParams {
            text_document_position: pos_params(uri.raw(), 1, 0),
            ch: "\n".to_string(),
            options: formatting_options(),
        })?
        .unwrap();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0].new_text, "x = 1\n");
    Ok(())
}

// `tests/astral.er` line 1 is `pair = ("𝒳", y)`: the `𝒳` is one char but two
// UTF-16 units, so the `y` is char column 13 and LSP column 14. Every request
// below goes through an LSP column and every answer must come back in one.

#[test]
fn test_astral_char_definition_and_references() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_ASTRAL).canonicalize()?)?;
    client.notify_open(&fixture(FILE_ASTRAL).to_string_lossy())?;
    // the cursor on `y` after the `𝒳`
    let resp = client.request_goto_definition(uri.clone().raw(), 1, 14)?;
    let Some(GotoDefinitionResponse::Scalar(location)) = resp else {
        return Err(format!("not a location: {resp:?}").into());
    };
    assert_eq!(location.range, oneline_range(0, 0, 1));
    // the references of `y`, one of them after the `𝒳`
    let locations = client.request_references(uri.raw(), 0, 0)?.unwrap();
    let ranges = locations.iter().map(|loc| loc.range).collect::<Vec<_>>();
    assert!(ranges.contains(&oneline_range(1, 14, 15)), "{ranges:?}");
    assert!(ranges.contains(&oneline_range(2, 4, 5)), "{ranges:?}");
    assert!(!ranges.contains(&oneline_range(1, 13, 14)), "{ranges:?}");
    Ok(())
}

#[test]
fn test_astral_char_hover_and_rename() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_ASTRAL).canonicalize()?)?;
    client.notify_open(&fixture(FILE_ASTRAL).to_string_lossy())?;
    let hover = client.request_hover(uri.clone().raw(), 1, 14)?.unwrap();
    let HoverContents::Array(contents) = hover.contents else {
        return Err("not an array".into());
    };
    let MarkedString::LanguageString(content) = &contents[1] else {
        return Err("not a language string".into());
    };
    assert_eq!(content.value, "y: {1}");
    let edit = client
        .request_rename(uri.clone().raw(), 1, 14, "yy")?
        .unwrap();
    let changes = edit.changes.unwrap();
    let edits = changes.get(&uri.raw()).unwrap();
    let ranges = edits.iter().map(|edit| edit.range).collect::<Vec<_>>();
    for expected in [
        oneline_range(0, 0, 1),
        oneline_range(1, 14, 15),
        oneline_range(2, 4, 5),
    ] {
        assert!(ranges.contains(&expected), "{expected:?} not in {ranges:?}");
    }
    assert_eq!(ranges.len(), 3, "{ranges:?}");
    Ok(())
}

#[test]
fn test_astral_char_completion_and_symbols() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_ASTRAL).canonicalize()?)?;
    client.notify_open(&fixture(FILE_ASTRAL).to_string_lossy())?;
    let resp = client.request_document_symbols(uri.clone().raw())?;
    let Some(DocumentSymbolResponse::Nested(symbols)) = resp else {
        return Err(format!("not nested symbols: {resp:?}").into());
    };
    let pair = symbols
        .iter()
        .find(|sym| sym.name == "pair")
        .ok_or("`pair` not found")?;
    assert_eq!(pair.selection_range, oneline_range(1, 0, 4));
    assert_eq!(pair.range, oneline_range(1, 0, 16));
    // `pair = ("𝒳", y.)`: the receiver is found from an LSP column
    client.notify_change(uri.clone().raw(), add_char(1, 15, "."))?;
    let resp = client.request_completion(uri.raw(), 1, 16, ".")?;
    let Some(CompletionResponse::Array(items)) = resp else {
        return Err(format!("not items: {resp:?}").into());
    };
    assert!(items.iter().any(|item| item.label == "abs"));
    Ok(())
}

#[test]
fn test_astral_char_diagnostics() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = NormalizedUrl::from_file_path(fixture(FILE_ASTRAL_ERR).canonicalize()?)?;
    client.notify_open(&fixture(FILE_ASTRAL_ERR).to_string_lossy())?;
    // `w = ("𝒳", undefined_name)`: the name is char 10-24, LSP 11-25
    let diags = wait_diagnostics_for(&mut client, &uri)?;
    let ranges = diags
        .diagnostics
        .iter()
        .map(|diag| diag.range)
        .collect::<Vec<_>>();
    assert!(
        ranges.contains(&oneline_range(0, 11, 25)),
        "no diagnostic on `undefined_name`: {ranges:?}"
    );
    Ok(())
}

/// Writes `code` to a file of the running test and returns it with its URI.
fn scratch_file(
    name: &str,
    code: &str,
) -> Result<(PathBuf, NormalizedUrl), Box<dyn std::error::Error>> {
    let path = fixture("tests/a.er").with_file_name(name);
    std::fs::write(&path, code)?;
    let uri = NormalizedUrl::from_file_path(path.canonicalize()?)?;
    Ok((path, uri))
}

/// The error is where a moved variable is used; where it was moved is another place,
/// which the client can show and jump to.
#[test]
#[exec_new_thread]
fn test_move_error_points_at_the_move() -> Result<(), Box<dyn std::error::Error>> {
    // the `v` that is moved is char 13 of its line, LSP 14
    let (path, uri) = scratch_file(
        "moved_value.er",
        "v = ![1]\nw = (\"𝒳\", 1, v)\nprint! v\ndiscard w\n",
    )?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&path.to_string_lossy())?;
    let diags = wait_nonempty_diagnostics_for(&mut client, &uri)?;
    let diag = diags
        .diagnostics
        .iter()
        .find(|diag| diag.message.contains("was moved in line 2"))
        .ok_or_else(|| format!("no move error: {:?}", diags.diagnostics))?;
    assert_eq!(diag.range, oneline_range(2, 7, 8));
    assert!(
        !diag.message.contains("value moved here"),
        "{}",
        diag.message
    );
    assert!(diag.message.contains("hint: "), "{}", diag.message);
    let related = diag.related_information.as_deref().unwrap_or_default();
    assert_eq!(related.len(), 1, "{related:?}");
    assert_eq!(related[0].message, "value moved here");
    assert_eq!(NormalizedUrl::new(related[0].location.uri.clone()), uri);
    assert_eq!(related[0].location.range, oneline_range(1, 14, 15));
    Ok(())
}

/// The position of an unused parameter is inside the definition of its function,
/// which is used and must not be deleted.
#[test]
#[exec_new_thread]
fn test_eliminate_unused_parameter_keeps_the_function() -> Result<(), Box<dyn std::error::Error>> {
    let (path, uri) = scratch_file("unused_param.er", "f x, y = x\nprint! f(1, 2)\n")?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&path.to_string_lossy())?;
    let diags = wait_nonempty_diagnostics_for(&mut client, &uri)?;
    let params = CodeActionParams {
        text_document: TextDocumentIdentifier::new(uri.clone().raw()),
        range: diags.diagnostics[0].range,
        context: CodeActionContext {
            diagnostics: diags.diagnostics.clone(),
            only: Some(vec![lsp_types::CodeActionKind::QUICKFIX]),
        },
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    };
    let actions = client
        .request::<CodeActionRequest>(params)?
        .ok_or("no code actions")?;
    let Some(CodeActionOrCommand::CodeAction(action)) = actions.into_iter().next() else {
        return Err("no quickfix".into());
    };
    let changes = action.edit.and_then(|e| e.changes).ok_or("no edit")?;
    let edits = changes.get(&uri.raw()).ok_or("no edits")?;
    assert_eq!(
        edits,
        &vec![TextEdit::new(oneline_range(0, 5, 6), "_".to_string())]
    );
    Ok(())
}

/// The server may have read the file from disk before the client opens it
/// with unsaved changes.
#[test]
#[exec_new_thread]
fn test_did_open_replaces_the_text_read_from_disk() -> Result<(), Box<dyn std::error::Error>> {
    let (_, uri) = scratch_file("unsaved.er", "x = 1\n")?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    assert_eq!(
        client.server.get_file_cache().get_entire_code(&uri)?,
        "x = 1\n"
    );
    client.server.dispatch(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": { "textDocument": {
            "uri": uri.clone().raw(), "languageId": "erg", "version": 1, "text": "y = 2\n",
        }},
    }))?;
    assert_eq!(
        client.server.get_file_cache().get_entire_code(&uri)?,
        "y = 2\n"
    );
    Ok(())
}

/// A document that is not a file (an unsaved editor tab) has no path.
#[test]
#[exec_new_thread]
fn test_non_file_uri() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    let uri = "untitled:Untitled-1";
    let notify = |method: &str, params: serde_json::Value| json!({ "jsonrpc": "2.0", "method": method, "params": params });
    client.server.dispatch(notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri, "languageId": "erg", "version": 1, "text": "x = 1\n" } }),
    ))?;
    client.server.dispatch(notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": "x = 2\n" }],
        }),
    ))?;
    client.server.dispatch(notify(
        "textDocument/didSave",
        json!({ "textDocument": { "uri": uri } }),
    ))?;
    client.request::<HoverRequest>(HoverParams {
        text_document_position_params: pos_params(lsp_types::Url::parse(uri)?, 0, 0),
        work_done_progress_params: Default::default(),
    })?;
    client.server.dispatch(notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": uri } }),
    ))?;
    Ok(())
}

/// Ids may be strings, in requests and in their cancellation.
#[test]
#[exec_new_thread]
fn test_string_ids() -> Result<(), Box<dyn std::error::Error>> {
    let (path, uri) = scratch_file("string_ids.er", "x = 1\n")?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&path.to_string_lossy())?;
    for id in ["not-a-number", "12345"] {
        client.server.dispatch(json!({
            "jsonrpc": "2.0",
            "method": "$/cancelRequest",
            "params": { "id": id },
        }))?;
    }
    // the answer has the id as it was sent, not a number read out of it
    for (id, method) in [
        ("77", "textDocument/prepareRename"),
        ("abc", "textDocument/hover"),
        ("def", "textDocument/unknownMethod"),
        ("78", "textDocument/rename"),
    ] {
        client.server.dispatch(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": {
                "textDocument": { "uri": uri.clone().raw() },
                "position": { "line": 0, "character": 0 },
                "newName": "y",
            },
        }))?;
    }
    for id in ["77", "abc", "def", "78"] {
        let answered = |msg: &serde_json::Value| msg.get("id") == Some(&json!(id));
        while !client.responses.iter().any(answered) {
            client.wait_messages(1)?;
        }
    }
    Ok(())
}

/// Rename drops the modules it edits, and has to check them again.
#[test]
#[exec_new_thread]
fn test_rename_rechecks_the_file() -> Result<(), Box<dyn std::error::Error>> {
    let (path, uri) = scratch_file("rename_recheck.er", "x = 1\nprint! x\n")?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&path.to_string_lossy())?;
    client
        .request_rename(uri.clone().raw(), 0, 0, "y")?
        .ok_or("no rename edit")?;
    // answered from the checked module only
    let definition = client.request_goto_definition(uri.raw(), 1, 7)?;
    assert!(definition.is_some(), "the module was not checked again");
    Ok(())
}

#[test]
#[exec_new_thread]
fn test_code_action_only() -> Result<(), Box<dyn std::error::Error>> {
    let (path, uri) = scratch_file("only.er", "x = 1\ny = x + 1\nf a = a\nz = f 1\n")?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&path.to_string_lossy())?;
    let mut titles = |range: Range, only: Option<&'static str>| {
        let params = CodeActionParams {
            text_document: TextDocumentIdentifier::new(uri.clone().raw()),
            range,
            context: CodeActionContext {
                diagnostics: vec![],
                only: only.map(|only| vec![only.into()]),
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        let actions = client.request::<CodeActionRequest>(params)?;
        Ok::<_, Box<dyn std::error::Error>>(
            actions
                .unwrap_or_default()
                .into_iter()
                .filter_map(|action| match action {
                    CodeActionOrCommand::CodeAction(action) => Some(action.title),
                    _ => None,
                })
                .collect::<Vec<_>>(),
        )
    };
    let selected = oneline_range(1, 4, 9);
    for only in ["refactor", "refactor.extract"] {
        let titles = titles(selected, Some(only))?;
        assert!(
            titles.iter().any(|t| t == "Extract into variable"),
            "{only}: {titles:?}"
        );
    }
    assert!(titles(selected, Some("quickfix"))?.is_empty());
    assert!(titles(selected, Some("source"))?.is_empty());
    // there is no way to apply "Inline function", on the definition or at a use
    for (line, col) in [(2, 0), (3, 4)] {
        let titles = titles(oneline_range(line, col, col), None)?;
        assert!(!titles.iter().any(|t| t == "Inline function"), "{titles:?}");
    }
    Ok(())
}

/// The links in a comment are at the words, however it is indented and whatever
/// follows it.
#[test]
#[exec_new_thread]
fn test_document_link_in_comment() -> Result<(), Box<dyn std::error::Error>> {
    let (path, uri) = scratch_file("doc_link.er", "x = 1\n    # math   \n")?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&path.to_string_lossy())?;
    let links = client
        .request::<DocumentLinkRequest>(DocumentLinkParams {
            text_document: TextDocumentIdentifier::new(uri.raw()),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })?
        .ok_or("no links")?;
    let ranges = links.iter().map(|link| link.range).collect::<Vec<_>>();
    assert_eq!(ranges, vec![oneline_range(1, 6, 10)]);
    Ok(())
}

/// Rename forgets the modules that import what it edits, and has to check them too.
#[test]
#[exec_new_thread]
fn test_rename_rechecks_the_importers() -> Result<(), Box<dyn std::error::Error>> {
    let (imported, imported_uri) = scratch_file("renamed_mod.er", ".x = 1\n")?;
    let (importer, uri) = scratch_file(
        "rename_importer.er",
        "m = import \"renamed_mod\"\nprint! m.x\n",
    )?;
    let mut client = Server::bind_fake_client();
    client.request_initialize()?;
    client.notify_initialized()?;
    client.notify_open(&imported.to_string_lossy())?;
    client.notify_open(&importer.to_string_lossy())?;
    client
        .request_rename(imported_uri.raw(), 0, 1, "y")?
        .ok_or("no rename edit")?;
    let definition = client.request_goto_definition(uri.raw(), 1, 9)?;
    assert!(definition.is_some(), "the importer was not checked again");
    Ok(())
}
