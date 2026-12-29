use std::path::{Path, PathBuf};

use erg_common::Str;
use erg_common::dict::Dict;
use erg_common::pathutil::NormalizedPathBuf;
use erg_common::shared::Shared;

/// The names of the Erg modules of a program.
///
/// The name of a module is a part of the names of its types (`sub/deep.C`), so a module
/// needs one name whoever imports it, and no two modules may share one. What an `import`
/// says will not do: `import "deep"` is one module in `sub/` and another one beside it.
#[derive(Debug, Clone, Default)]
pub struct SharedModuleNames(Shared<ModuleNames>);

#[derive(Debug, Default)]
struct ModuleNames {
    names: Dict<NormalizedPathBuf, Str>,
    paths: Dict<Str, NormalizedPathBuf>,
    /// The full path of the main module, and the one it was given by
    main: Option<(PathBuf, PathBuf)>,
}

impl SharedModuleNames {
    pub fn new() -> Self {
        Self::default()
    }

    /// Give the module a name, if it has none: the path from the directory of the main
    /// module, or what the `import` says if the module is not in there (the standard library).
    pub fn register(&self, path: &NormalizedPathBuf, main_dir: &Path, imported_as: &Str) -> Str {
        if let Some(name) = self.get(path) {
            return name;
        }
        // `NormalizedPathBuf` may be in lower case
        let full = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let main_dir = main_dir
            .canonicalize()
            .unwrap_or_else(|_| main_dir.to_path_buf());
        let name = match full.strip_prefix(main_dir) {
            Ok(relative) => module_name(relative),
            Err(_) => imported_as.clone(),
        };
        let mut this = self.0.borrow_mut();
        // another thread may have been faster
        if let Some(name) = this.names.get(path) {
            return name.clone();
        }
        let name = if this.paths.contains_key(&name) || name.is_empty() {
            module_name(&full)
        } else {
            name
        };
        this.names.insert(path.clone(), name.clone());
        this.paths.insert(name.clone(), path.clone());
        name
    }

    /// `path`: as the user wrote it. The module goes by it, in error messages too.
    pub fn set_main(&self, path: &Path) {
        let main = path.canonicalize().ok().and_then(|full| {
            let is_same = NormalizedPathBuf::from(&full) == NormalizedPathBuf::from(path);
            (!is_same).then(|| (full, path.to_path_buf()))
        });
        self.0.borrow_mut().main = main;
    }

    /// The path the module that an `import` was resolved to goes by. An `import` of the main
    /// module, `main.er`, is resolved to `/foo/main.er`, and would load it as another module.
    pub fn path_of(&self, resolved: PathBuf) -> PathBuf {
        match &self.0.borrow().main {
            Some((full, main)) if resolved.canonicalize().is_ok_and(|path| &path == full) => {
                main.clone()
            }
            _ => resolved,
        }
    }

    pub fn get(&self, path: &NormalizedPathBuf) -> Option<Str> {
        self.0.borrow().names.get(path).cloned()
    }

    pub fn get_path(&self, name: &str) -> Option<NormalizedPathBuf> {
        self.0.borrow().paths.get(name).cloned()
    }

    pub fn rename_path(&self, old: &NormalizedPathBuf, new: NormalizedPathBuf) {
        let mut this = self.0.borrow_mut();
        if let Some(name) = this.names.remove(old) {
            this.paths.insert(name.clone(), new.clone());
            this.names.insert(new, name);
        }
    }

    pub fn initialize(&self) {
        *self.0.borrow_mut() = ModuleNames::default();
    }
}

/// `sub/deep.er` => `sub/deep`, `sub/__init__.er` => `sub`
fn module_name(path: &Path) -> Str {
    let name = path.to_string_lossy().replace('\\', "/");
    let name = name.trim_end_matches(".er");
    Str::rc(name.strip_suffix("/__init__").unwrap_or(name))
}
