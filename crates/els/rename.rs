use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde_json::Value;
use serde_json::json;

use lsp_types::{
    DocumentChangeOperation, DocumentChanges, OneOf, OptionalVersionedTextDocumentIdentifier,
    PrepareRenameResponse, RenameFile, RenameFilesParams, RenameParams, ResourceOp,
    TextDocumentEdit, TextDocumentPositionParams, TextEdit, Url, WorkspaceEdit,
};

use erg_common::dict::Dict;
use erg_common::pathutil::NormalizedPathBuf;
use erg_common::set::Set;
use erg_common::shared::Shared;
use erg_common::traits::{Locational, Stream};

use erg_compiler::artifact::BuildRunnable;
use erg_compiler::erg_parser::parse::Parsable;
use erg_compiler::hir::{Expr, Literal};
use erg_compiler::varinfo::{AbsLocation, VarKind};

#[allow(unused_imports)]
use crate::_log;
use crate::server::{ELSResult, RedirectableStdout, Server};
use crate::util::{self, NormalizedUrl};

/// Marks files as being edited until it is dropped.
struct EditingGuard {
    editing: Shared<Set<NormalizedUrl>>,
    uris: Vec<NormalizedUrl>,
}

impl EditingGuard {
    fn new(editing: Shared<Set<NormalizedUrl>>) -> Self {
        Self {
            editing,
            uris: vec![],
        }
    }

    fn insert(&mut self, uri: NormalizedUrl) {
        self.editing.borrow_mut().insert(uri.clone());
        self.uris.push(uri);
    }
}

impl Drop for EditingGuard {
    fn drop(&mut self) {
        let mut editing = self.editing.borrow_mut();
        for uri in &self.uris {
            editing.remove(uri);
        }
    }
}

impl<Checker: BuildRunnable, Parser: Parsable> Server<Checker, Parser> {
    pub(crate) fn rename(&mut self, msg: &Value, id: i64) -> ELSResult<()> {
        let params = RenameParams::deserialize(&msg["params"])?;
        self.send_log(format!("rename request: {params:?}"))?;
        let uri = NormalizedUrl::new(params.text_document_position.text_document.uri);
        let pos = params.text_document_position.position;
        if let Some(tok) = self.file_cache.get_symbol(&uri, pos) {
            // _log!(self, "tok: {tok}");
            if let Some(vi) = self
                .get_visitor(&uri)
                .and_then(|visitor| visitor.get_info(&tok))
            {
                let mut changes: HashMap<Url, Vec<TextEdit>> = HashMap::new();
                let is_std = vi
                    .def_loc
                    .module
                    .as_ref()
                    .map(|path| path.starts_with(&self.erg_path))
                    .unwrap_or(false);
                let kind = if vi.t.is_method() {
                    "method"
                } else if vi.t.is_subr() {
                    "subroutine"
                } else {
                    "variable"
                };
                if vi.def_loc.loc.is_unknown() || is_std {
                    let error_reason = match vi.kind {
                        VarKind::Builtin => {
                            format!("this is a builtin {kind} and cannot be renamed")
                        }
                        VarKind::FixedAuto => {
                            format!("this is a fixed auto {kind} and cannot be renamed")
                        }
                        _ if is_std => {
                            "this is a standard library API and cannot be renamed".to_string()
                        }
                        _ => format!("this {kind} cannot be renamed"),
                    };
                    let edit = WorkspaceEdit::new(changes);
                    self.send_stdout(&json!({ "jsonrpc": "2.0", "id": id, "result": edit }))?;
                    return self.send_error_info(error_reason);
                }
                self.commit_change(&mut changes, &vi.def_loc, params.new_name.clone());
                if let Some(value) = self.shared.index.get_refs(&vi.def_loc) {
                    // self.send_log(format!("referrers: {referrers:?}"))?;
                    for referrer in value.referrers.iter() {
                        self.commit_change(&mut changes, referrer, params.new_name.clone());
                    }
                }
                let mut targets = self.dependencies_of(&uri);
                let changed = changes
                    .keys()
                    .map(|uri| NormalizedUrl::new(uri.clone()))
                    .collect::<Vec<_>>();
                // Nothing else is to check these files while the client is editing them.
                let mut editing = EditingGuard::new(self.file_cache.editing.clone());
                targets.iter().for_each(|uri| editing.insert(uri.clone()));
                let check_lock = self.check_lock.clone();
                let _guard = check_lock.lock().unwrap_or_else(|e| e.into_inner());
                for uri in &changed {
                    for cleared in self.clear_cache(uri) {
                        if !targets.contains(&cleared) {
                            editing.insert(cleared.clone());
                            targets.push(cleared);
                        }
                    }
                }
                let timestamps = self.get_timestamps(changes.keys());
                let edit = WorkspaceEdit::new(changes);
                self.send_stdout(&json!({ "jsonrpc": "2.0", "id": id, "result": edit }))?;
                for _ in 0..20 {
                    self.send_log("waiting for file to be modified...")?;
                    if self.all_changed(&timestamps) {
                        break;
                    }
                    sleep(Duration::from_millis(50));
                }
                // `check_file` skips what is being edited
                drop(editing);
                // The disk has the new text of a file the client has not open. The edits
                // to an open one arrive as `didChange`, after this returns.
                for uri in &changed {
                    if !self.file_cache.is_open(uri) {
                        let _ = self.file_cache.reload_from_disk(uri);
                    }
                }
                let mut checked = Set::new();
                // recheck dependencies, the file itself and then what was cleared
                for target in targets {
                    let Ok(code) = self.file_cache.get_entire_code(&target) else {
                        continue;
                    };
                    self.check_file(target, code, &mut checked)?;
                }
                self.send_empty_diagnostics(checked)?;
                return Ok(());
            }
        }
        self.send_stdout(&json!({ "jsonrpc": "2.0", "id": id, "result": Value::Null }))
    }

    /// `textDocument/prepareRename`: validate that the symbol under the cursor can
    /// be renamed and return the range it spans (so the editor can pre-select it).
    /// Returns `null` when the position is not a renameable user-defined symbol.
    pub(crate) fn prepare_rename(&mut self, msg: &Value, id: i64) -> ELSResult<()> {
        let params = TextDocumentPositionParams::deserialize(&msg["params"])?;
        let uri = NormalizedUrl::new(params.text_document.uri);
        let pos = params.position;
        if let Some(tok) = self.file_cache.get_symbol(&uri, pos)
            && let Some(vi) = self
                .get_visitor(&uri)
                .and_then(|visitor| visitor.get_info(&tok))
        {
            let is_std = vi
                .def_loc
                .module
                .as_ref()
                .map(|path| path.starts_with(&self.erg_path))
                .unwrap_or(false);
            let renameable = !vi.def_loc.loc.is_unknown()
                && !is_std
                && !matches!(vi.kind, VarKind::Builtin | VarKind::FixedAuto);
            if renameable && let Some(range) = self.loc_to_range(&uri, tok.loc()) {
                let result = PrepareRenameResponse::RangeWithPlaceholder {
                    range,
                    placeholder: tok.content.to_string(),
                };
                return self.send_stdout(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
            }
        }
        // the position is not a renameable symbol
        self.send_stdout(&json!({ "jsonrpc": "2.0", "id": id, "result": Value::Null }))
    }

    fn commit_change(
        &self,
        changes: &mut HashMap<Url, Vec<TextEdit>>,
        abs_loc: &AbsLocation,
        new_name: String,
    ) {
        if let Some(path) = &abs_loc.module {
            let Ok(def_uri) = Url::from_file_path(path) else {
                return;
            };
            let Some(range) = self.abs_loc_to_range(abs_loc) else {
                return;
            };
            let edit = TextEdit::new(range, new_name);
            if let Some(edits) = changes.get_mut(&def_uri) {
                edits.push(edit);
            } else {
                changes.insert(def_uri, vec![edit]);
            }
        }
    }

    fn get_timestamps<'a, I: Iterator<Item = &'a Url>>(&self, urls: I) -> Dict<Url, SystemTime> {
        urls.map(|url| {
            let timestamp = util::get_metadata_from_uri(url)
                .and_then(|md| Ok(md.modified()?))
                .unwrap_or(SystemTime::now());
            (url.clone(), timestamp)
        })
        .collect()
    }

    fn all_changed(&self, timestamps: &Dict<Url, SystemTime>) -> bool {
        timestamps.iter().all(|(url, timestamp)| {
            util::get_metadata_from_uri(url)
                .and_then(|md| Ok(md.modified()? != *timestamp))
                .unwrap_or(false)
        })
    }

    /// self is __included__.
    /// if self is not in the graph, return empty vec
    pub fn dependencies_of(&self, uri: &NormalizedUrl) -> Vec<NormalizedUrl> {
        let graph = &self.shared.graph;
        let path = NormalizedPathBuf::from(util::uri_to_path(uri));
        if let Err(err) = graph.sort() {
            // maybe key not found == self is not in the graph
            crate::_log!(self, "err: {err}");
            return vec![];
        };
        // Lock the graph once: with a thread waiting to write to it in between,
        // locking it again would be a deadlock.
        let graph = graph.ref_inner();
        let Some(self_node) = graph.get_node(&path) else {
            return vec![];
        };
        graph
            .iter()
            .filter(|node| node.id == path || self_node.depends_on(&node.id))
            .filter_map(|node| {
                Some(NormalizedUrl::new(
                    Url::from_file_path(node.id.to_path_buf()).ok()?,
                ))
            })
            .collect()
    }

    /// self is __not included__
    pub fn dependents_of(&self, uri: &NormalizedUrl) -> Vec<NormalizedUrl> {
        let graph = &self.shared.graph;
        let path = NormalizedPathBuf::from(util::uri_to_path(uri));
        graph
            .ref_inner()
            .iter()
            .filter(|node| node.depends_on(&path))
            .filter_map(|node| {
                Some(NormalizedUrl::new(
                    Url::from_file_path(node.id.to_path_buf()).ok()?,
                ))
            })
            .collect()
    }
}

impl<Checker: BuildRunnable, Parser: Parsable> Server<Checker, Parser> {
    fn collect_module_changes(
        &mut self,
        old_uri: &NormalizedUrl,
        new_uri: &NormalizedUrl,
    ) -> HashMap<Url, Vec<TextEdit>> {
        let mut changes = HashMap::new();
        let old_file = util::uri_to_path(old_uri);
        let new_file = util::uri_to_path(new_uri);
        if strip_module_ext(&old_file).as_os_str().is_empty()
            || strip_module_ext(&new_file).as_os_str().is_empty()
        {
            return changes;
        }
        for dep in self.dependents_of(old_uri) {
            let dep_path = util::uri_to_path(&dep);
            let Some(old_import) = import_path_from(&dep_path, &old_file) else {
                continue;
            };
            let Some(new_import) = import_path_from(&dep_path, &new_file) else {
                continue;
            };
            if old_import == new_import {
                continue;
            }
            let imports = self.search_imports(&dep, &old_import);
            let edits = imports
                .iter()
                .filter_map(|lit| {
                    Some(TextEdit::new(
                        self.loc_to_range(&dep, lit.loc())?,
                        rewrite_import_literal(&lit.token.content, &new_import),
                    ))
                })
                .collect();
            changes.insert(dep.raw(), edits);
        }
        changes
    }

    fn search_imports(&self, target: &NormalizedUrl, needle_module_name: &str) -> Vec<Literal> {
        let mut imports = vec![];
        if let Some(hir) = self.get_hir(target) {
            for chunk in hir.module.iter() {
                imports.extend(Self::extract_import_symbols(chunk, needle_module_name));
            }
        }
        imports
    }

    fn extract_import_symbols(expr: &Expr, needle_module_name: &str) -> Vec<Literal> {
        match expr {
            Expr::Def(def) if def.def_kind().is_import() => {
                let Some(Expr::Call(import_call)) = def.body.block.first() else {
                    return vec![];
                };
                let Some(module_name) = import_call.args.get_left_or_key("Path") else {
                    return vec![];
                };
                match module_name {
                    Expr::Literal(lit)
                        if import_literal_matches(&lit.token.content, needle_module_name) =>
                    {
                        vec![lit.clone()]
                    }
                    _ => vec![],
                }
            }
            Expr::Def(def) => def
                .body
                .block
                .iter()
                .flat_map(|e| Self::extract_import_symbols(e, needle_module_name))
                .collect(),
            Expr::Compound(block) | Expr::Code(block) => block
                .iter()
                .flat_map(|e| Self::extract_import_symbols(e, needle_module_name))
                .collect(),
            Expr::Dummy(dummy) => dummy
                .iter()
                .flat_map(|e| Self::extract_import_symbols(e, needle_module_name))
                .collect(),
            _ => vec![],
        }
    }

    fn rename_linked_files(
        &self,
        renames: &mut Vec<DocumentChangeOperation>,
        old_uri: &NormalizedUrl,
        new_uri: &NormalizedUrl,
    ) {
        if old_uri.as_str().ends_with(".d.er") {
            let Ok(old_uri) = Url::parse(&old_uri.as_str().replace(".d.er", ".py")) else {
                return;
            };
            let Ok(new_uri) = Url::parse(&new_uri.as_str().replace(".d.er", ".py")) else {
                return;
            };
            let rename = DocumentChangeOperation::Op(ResourceOp::Rename(RenameFile {
                old_uri,
                new_uri,
                options: None,
                annotation_id: None,
            }));
            renames.push(rename);
        } else if old_uri.as_str().ends_with(".py") {
            let d_er_file = PathBuf::from(old_uri.as_str().replace(".py", ".d.er"));
            if d_er_file.exists() {
                let Ok(old_uri) = Url::from_file_path(&d_er_file) else {
                    return;
                };
                let Ok(new_uri) = Url::parse(&new_uri.as_str().replace(".py", ".d.er")) else {
                    return;
                };
                let rename = DocumentChangeOperation::Op(ResourceOp::Rename(RenameFile {
                    old_uri,
                    new_uri,
                    options: None,
                    annotation_id: None,
                }));
                renames.push(rename);
            }
        }
    }

    /// Rename .er files and rewrite the imports of the dependent files.
    /// This does not update `file_cache`, the editing is done by a `didChange` request.
    pub(crate) fn handle_will_rename_files(
        &mut self,
        params: RenameFilesParams,
    ) -> ELSResult<Option<WorkspaceEdit>> {
        self.send_log("workspace/willRenameFiles request")?;
        let mut edits = HashMap::new();
        let mut renames = vec![];
        for file in &params.files {
            let Ok(old) = Url::parse(&file.old_uri) else {
                continue;
            };
            let old_uri = NormalizedUrl::new(old);
            let Ok(new) = Url::parse(&file.new_uri) else {
                continue;
            };
            let new_uri = NormalizedUrl::new(new);
            edits.extend(self.collect_module_changes(&old_uri, &new_uri));
            self.rename_linked_files(&mut renames, &old_uri, &new_uri);
            let Some(entry) = self.remove_module_entry(&old_uri) else {
                continue;
            };
            self.insert_module_entry(new_uri.clone(), entry);
            let Some(entry) = self.steal_entry(&old_uri) else {
                continue;
            };
            self.previous
                .remove(&NormalizedPathBuf::from(old_uri.to_file_path().unwrap()));
            self.shared.rename_path(
                &old_uri.to_file_path().unwrap().into(),
                new_uri.to_file_path().unwrap().into(),
            );
            self.restore_entry(new_uri, entry);
        }
        self.file_cache.rename_files(&params)?;
        let changes = {
            let edits = edits.into_iter().map(|(uri, edits)| {
                let text_document = OptionalVersionedTextDocumentIdentifier { uri, version: None };
                let edit = TextDocumentEdit {
                    text_document,
                    edits: edits.into_iter().map(OneOf::Left).collect(),
                };
                DocumentChangeOperation::Edit(edit)
            });
            let ops = edits.chain(renames).collect();
            DocumentChanges::Operations(ops)
        };
        let edit = WorkspaceEdit {
            document_changes: Some(changes),
            ..Default::default()
        };
        Ok(Some(edit))
    }
}

fn strip_module_ext(path: &Path) -> PathBuf {
    let mut p = path.to_path_buf();
    let fname = p
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if matches!(
        fname.as_str(),
        "__init__.er" | "__init__.d.er" | "__init__.py"
    ) {
        p.pop();
        return p;
    }
    if let Some(stem) = fname.strip_suffix(".d.er") {
        p.set_file_name(stem);
        return p;
    }
    p.set_extension("");
    p
}

fn import_path_from(importer: &Path, imported: &Path) -> Option<String> {
    let from_dir = importer.parent()?;
    let imported = strip_module_ext(imported);
    imported
        .strip_prefix(from_dir)
        .ok()
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .filter(|s| !s.is_empty())
}

fn unquote_import(lit: &str) -> &str {
    lit.trim()
        .trim_start_matches(['"', '\''])
        .trim_end_matches(['"', '\''])
}

fn import_literal_matches(lit: &str, needle: &str) -> bool {
    let imported = unquote_import(lit).trim_start_matches("./");
    let needle = needle.trim_start_matches("./");
    imported == needle
}

fn rewrite_import_literal(lit: &str, new: &str) -> String {
    let trimmed = lit.trim();
    let quote = trimmed
        .chars()
        .next()
        .filter(|c| *c == '"' || *c == '\'')
        .unwrap_or('"');
    let inner = unquote_import(trimmed);
    let prefix = if inner.starts_with("./") { "./" } else { "" };
    format!("{quote}{prefix}{new}{quote}")
}
