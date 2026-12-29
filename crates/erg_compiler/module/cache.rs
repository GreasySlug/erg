use std::borrow::Borrow;
use std::fmt;
use std::hash::Hash;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, Ordering};

use erg_common::Str;
use erg_common::config::ErgConfig;
use erg_common::dict::Dict;
use erg_common::levenshtein::get_similar_name;
use erg_common::pathutil::NormalizedPathBuf;
use erg_common::set::Set;
use erg_common::shared::{
    MappedRwLockReadGuard, MappedRwLockWriteGuard, RwLockReadGuard, RwLockWriteGuard, Shared,
};
use erg_common::spawn::safe_yield;
use erg_parser::ast::Module;

use crate::build_package::CheckStatus;
use crate::context::ModuleContext;
use crate::hir::HIR;
use crate::ty::ValueObj;
use crate::varinfo::AbsLocation;

const BUILTINS: &str = "<builtins>";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModId(usize);

impl ModId {
    pub const fn new(id: usize) -> Self {
        Self(id)
    }
    pub const fn builtin() -> Self {
        Self(0)
    }
    pub const fn main() -> Self {
        Self(1)
    }
}

#[derive(Debug, Clone)]
pub struct ModuleEntry {
    pub id: ModId, // builtin == 0, __main__ == 1
    /// mainly for ELS
    pub ast: Option<Module>,
    pub hir: Option<HIR>,
    pub module: ModuleContext,
    pub status: CheckStatus,
}

impl fmt::Display for ModuleEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ModuleEntry(id = {}, name = {})",
            self.id.0, self.module.context.name
        )
    }
}

impl ModuleEntry {
    pub const fn new(
        id: ModId,
        ast: Option<Module>,
        hir: Option<HIR>,
        ctx: ModuleContext,
        status: CheckStatus,
    ) -> Self {
        Self {
            id,
            ast,
            hir,
            module: ctx,
            status,
        }
    }

    pub fn builtin(ctx: ModuleContext) -> Self {
        Self {
            id: ModId::builtin(),
            ast: None,
            hir: None,
            module: ctx,
            status: CheckStatus::Succeed,
        }
    }

    pub const fn cfg(&self) -> &ErgConfig {
        &self.module.context.cfg
    }

    pub const fn is_complete(&self) -> bool {
        self.status.is_succeed() && self.ast.is_some() && self.hir.is_some()
    }
}

/// `IRs = ModuleEntry - ModuleContext`
pub struct IRs {
    pub id: ModId,
    pub ast: Option<Module>,
    pub hir: Option<HIR>,
    pub status: CheckStatus,
}

impl IRs {
    pub const fn new(
        id: ModId,
        ast: Option<Module>,
        hir: Option<HIR>,
        status: CheckStatus,
    ) -> Self {
        Self {
            id,
            ast,
            hir,
            status,
        }
    }
}

/// Caches checked modules.
/// In addition to being queried here when re-imported, it is also used when linking
/// (Erg links all scripts defined in erg and outputs them to a single pyc file).
///
/// The entries are boxed because references to them are held without the lock (`raw_*`)
/// while other threads register modules. Not boxed, they would be moved when the
/// dictionary grows, and the references would dangle.
#[derive(Debug, Default)]
pub struct ModuleCache {
    cache: Dict<NormalizedPathBuf, Box<ModuleEntry>>,
    /// The context of `<builtins>` in `cache`, or null if there is none. It is looked up
    /// without the lock, and `cache` cannot be while it may be written to.
    builtins: AtomicPtr<ModuleContext>,
    last_id: usize,
}

impl fmt::Display for ModuleCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "ModuleCache {{")?;
        for (path, entry) in self.cache.iter() {
            writeln!(f, "{}: {}, ", path.display(), entry)?;
        }
        write!(f, "}}")
    }
}

impl IntoIterator for ModuleCache {
    type Item = (NormalizedPathBuf, ModuleEntry);
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.cache
            .into_iter()
            .map(|(path, entry)| (path, *entry))
            .collect::<Vec<_>>()
            .into_iter()
    }
}

impl ModuleCache {
    pub fn new() -> Self {
        Self {
            cache: Dict::new(),
            builtins: AtomicPtr::new(null_mut()),
            last_id: 0,
        }
    }

    /// Every entry has to be added by this.
    fn insert(&mut self, path: NormalizedPathBuf, entry: ModuleEntry) {
        self.insert_boxed(path, Box::new(entry));
    }

    fn insert_boxed(&mut self, path: NormalizedPathBuf, entry: Box<ModuleEntry>) {
        let is_builtins = &*path == Path::new(BUILTINS);
        self.cache.insert(path, entry);
        if is_builtins {
            let entry = self.cache.get_mut(Path::new(BUILTINS)).unwrap();
            self.builtins.store(&mut entry.module, Ordering::Release);
        }
    }

    /// Every entry has to be removed by this.
    fn remove_boxed<Q: Eq + Hash + ?Sized>(&mut self, path: &Q) -> Option<Box<ModuleEntry>>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        let entry = self.cache.remove(path)?;
        if std::ptr::eq(self.builtins.load(Ordering::Acquire), &entry.module) {
            self.builtins.store(null_mut(), Ordering::Release);
        }
        Some(entry)
    }

    pub fn get<P: Eq + Hash + ?Sized>(&self, path: &P) -> Option<&ModuleEntry>
    where
        NormalizedPathBuf: Borrow<P>,
    {
        self.cache.get(path).map(|entry| &**entry)
    }

    pub fn get_mut<Q: Eq + Hash + ?Sized>(&mut self, path: &Q) -> Option<&mut ModuleEntry>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        self.cache.get_mut(path).map(|entry| &mut **entry)
    }

    pub fn register(
        &mut self,
        path: NormalizedPathBuf,
        ast: Option<Module>,
        hir: Option<HIR>,
        ctx: ModuleContext,
        status: CheckStatus,
    ) {
        self.last_id += 1;
        let id = ModId::new(self.last_id);
        let entry = ModuleEntry::new(id, ast, hir, ctx, status);
        self.insert(path, entry);
    }

    pub fn remove<Q: Eq + Hash + ?Sized>(&mut self, path: &Q) -> Option<ModuleEntry>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        self.remove_boxed(path).map(|entry| *entry)
    }

    pub fn remove_by_id(&mut self, id: ModId) -> Option<ModuleEntry> {
        if let Some(name) = self.cache.iter().find_map(|(name, ent)| {
            if ent.id == id {
                Some(name.clone())
            } else {
                None
            }
        }) {
            self.remove(&name)
        } else {
            None
        }
    }

    pub fn get_similar_name(&self, name: &str) -> Option<Str> {
        get_similar_name(
            self.cache
                .iter()
                .map(|(v, _)| v.to_str().unwrap_or_default()),
            name,
        )
        .map(Str::rc)
    }

    pub fn rename_path(&mut self, old: &NormalizedPathBuf, new: NormalizedPathBuf) {
        if let Some(entry) = self.remove_boxed(old) {
            self.insert_boxed(new, entry);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&NormalizedPathBuf, &ModuleEntry)> {
        self.cache.iter().map(|(path, entry)| (path, &**entry))
    }

    pub fn values(&self) -> impl Iterator<Item = &ModuleEntry> {
        self.cache.values().map(|entry| &**entry)
    }

    pub fn clear(&mut self) {
        self.builtins.store(null_mut(), Ordering::Release);
        self.cache.clear();
    }

    pub fn take(&mut self) -> Self {
        Self {
            cache: std::mem::take(&mut self.cache),
            builtins: AtomicPtr::new(self.builtins.swap(null_mut(), Ordering::AcqRel)),
            last_id: self.last_id,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SharedModuleCache(Shared<ModuleCache>);

impl fmt::Display for SharedModuleCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Shared{}", self.0)
    }
}

impl SharedModuleCache {
    pub fn new() -> Self {
        Self(Shared::new(ModuleCache::new()))
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().cache.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.borrow().cache.len()
    }

    pub fn get<Q: Eq + Hash + ?Sized>(
        &self,
        path: &Q,
    ) -> Option<MappedRwLockReadGuard<'_, ModuleEntry>>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        RwLockReadGuard::try_map(self.0.borrow(), |cache| cache.get(path)).ok()
    }

    pub fn get_mut<Q: Eq + Hash + ?Sized>(
        &self,
        path: &Q,
    ) -> Option<MappedRwLockWriteGuard<'_, ModuleEntry>>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        RwLockWriteGuard::try_map(self.0.borrow_mut(), |cache| cache.get_mut(path)).ok()
    }

    pub fn ref_ctx<Q: Eq + Hash + ?Sized>(
        &self,
        path: &Q,
    ) -> Option<MappedRwLockReadGuard<'_, ModuleContext>>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        RwLockReadGuard::try_map(self.0.borrow(), |cache| {
            cache.get(path).map(|ent| &ent.module)
        })
        .ok()
    }

    /// FIXME: see the comment in this function
    pub fn raw_ref_ctx<Q: Eq + Hash + ?Sized>(&self, path: &Q) -> Option<&ModuleContext>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        // Check if the module can be borrowed
        // If you delete `_ref`, this function returns `None` even if the key exists in rare cases
        let _ref = self.0.borrow();
        let ref_ = unsafe { self.0.as_ptr().as_ref().unwrap() };
        ref_.get(path).map(|entry| &entry.module)
    }

    pub fn raw_ref_ctx_with_timeout<Q: Eq + Hash + ?Sized>(
        &self,
        path: &Q,
        timeout: std::time::Duration,
    ) -> Option<&ModuleContext>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        let _ref = self.0.try_borrow_for(timeout)?;
        let ref_ = unsafe { self.0.as_ptr().as_ref().unwrap() };
        ref_.get(path).map(|entry| &entry.module)
    }

    // HACK: <builtins> is referenced very frequently and mutable references are not taken,
    // so it can be taken without lock.
    pub fn raw_ref_builtins_ctx(&self) -> Option<&ModuleContext> {
        // Only this field is looked at: another thread may be writing to the others.
        // The context is boxed and stays where it is when modules are registered.
        unsafe {
            let builtins = &(*self.0.as_ptr()).builtins;
            builtins.load(Ordering::Acquire).as_ref()
        }
    }

    pub fn register<P: Into<NormalizedPathBuf>>(
        &self,
        path: P,
        ast: Option<Module>,
        hir: Option<HIR>,
        ctx: ModuleContext,
        status: CheckStatus,
    ) {
        self.0
            .borrow_mut()
            .register(path.into(), ast, hir, ctx, status);
    }

    pub fn insert(&self, path: NormalizedPathBuf, entry: ModuleEntry) {
        self.0.borrow_mut().insert(path, entry);
    }

    /// Move the module to another cache, if it is in this one. A reader that does not find it
    /// here and then looks into `other` finds it there, whenever it does so.
    pub fn move_to(&self, other: &Self, path: &NormalizedPathBuf) {
        loop {
            // Waiting for one lock while holding the other could be a deadlock:
            // readers hold one while they look into the other.
            if let Some(mut to) = other.0.try_borrow_mut()
                && let Some(mut from) = self.0.try_borrow_mut()
            {
                if let Some(entry) = from.remove_boxed(path) {
                    to.insert_boxed(path.clone(), entry);
                }
                return;
            }
            safe_yield();
        }
    }

    pub fn remove<Q: Eq + Hash + ?Sized>(&self, path: &Q) -> Option<ModuleEntry>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        let mut cache = loop {
            if let Some(cache) = self.0.try_borrow_mut() {
                break cache;
            }
            safe_yield();
        };
        cache.remove(path)
    }

    #[allow(clippy::result_unit_err)]
    pub fn try_remove<Q: Eq + Hash + ?Sized>(&self, path: &Q) -> Result<Option<ModuleEntry>, ()>
    where
        NormalizedPathBuf: Borrow<Q>,
    {
        if let Some(mut lock) = self.0.try_borrow_mut() {
            Ok(lock.remove(path))
        } else {
            Err(())
        }
    }

    pub fn remove_by_id(&self, id: ModId) -> Option<ModuleEntry> {
        self.0.borrow_mut().remove_by_id(id)
    }

    pub fn get_similar_name(&self, name: &str) -> Option<Str> {
        self.0.borrow().get_similar_name(name)
    }

    pub fn initialize(&self) {
        let builtin_path = NormalizedPathBuf::from(BUILTINS);
        let Some(builtin) = self.remove(&builtin_path) else {
            return;
        };
        self.0.borrow_mut().clear();
        self.register(
            builtin_path,
            None,
            None,
            builtin.module,
            CheckStatus::Succeed,
        );
    }

    pub fn rename_path<P: Into<NormalizedPathBuf>>(&self, path: &NormalizedPathBuf, new: P) {
        self.0.borrow_mut().rename_path(path, new.into());
    }

    pub fn ref_inner(
        &self,
    ) -> MappedRwLockReadGuard<'_, Dict<NormalizedPathBuf, Box<ModuleEntry>>> {
        RwLockReadGuard::map(self.0.borrow(), |mc| &mc.cache)
    }

    pub fn raw_values(&self) -> impl Iterator<Item = &ModuleEntry> {
        let _ref = self.0.borrow();
        let ref_ = unsafe { self.0.as_ptr().as_ref().unwrap() };
        // collected under the lock: the dictionary may change while it is iterated over
        ref_.values().collect::<Vec<_>>().into_iter()
    }

    pub fn raw_iter(&self) -> impl Iterator<Item = (&NormalizedPathBuf, &ModuleEntry)> {
        let _ref = self.0.borrow();
        let ref_ = unsafe { self.0.as_ptr().as_ref().unwrap() };
        ref_.iter().collect::<Vec<_>>().into_iter()
    }

    pub fn take(&self) -> ModuleCache {
        self.0.borrow_mut().take()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeneralizationResult {
    pub impl_trait: bool,
    pub is_subtype: bool,
}

/// A call of a user-defined const function, by everything that decides its
/// result: the scope that defined it -- the module *and* the scope's name,
/// because a class method and a module-level function may share a name --
/// the function's name (const names cannot be shadowed within a scope) and
/// the arguments.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConstCallKey {
    pub module: NormalizedPathBuf,
    /// the defining scope's name (`<module>`, a class name, ...)
    pub scope: Str,
    pub name: Str,
    pub pos_args: Vec<ValueObj>,
    /// sorted by name, because `Dict`'s order is a hash order
    pub kw_args: Vec<(Str, ValueObj)>,
}

/// Results of user-defined const calls.
///
/// A const function is pure -- that is what makes it const -- so the same
/// arguments give the same value, and `Fib(20)` is otherwise exponentially many
/// evaluations of the same handful of calls. Each one clones the caller's
/// `Context`, which costs on the order of a millisecond and grows with the
/// module, so this is not a small constant factor.
#[derive(Debug, Clone, Default)]
pub struct SharedConstCallCache(Shared<Dict<ConstCallKey, ValueObj>>);

/// The key is built from values, never mutated in place.
impl erg_common::traits::Immutable for ConstCallKey {}

impl SharedConstCallCache {
    pub fn new() -> Self {
        Self(Shared::new(Dict::new()))
    }

    pub fn get(&self, key: &ConstCallKey) -> Option<ValueObj> {
        self.0.borrow().get(key).cloned()
    }

    pub fn insert(&self, key: ConstCallKey, value: ValueObj) {
        self.0.borrow_mut().insert(key, value);
    }

    pub fn initialize(&self) {
        self.0.borrow_mut().clear();
    }

    /// Drop what a module defined, for when it is recompiled.
    pub fn remove_module(&self, path: &NormalizedPathBuf) {
        self.0.borrow_mut().retain(|key, _| key.module != *path);
    }
}

#[derive(Debug, Clone, Default)]
pub struct SharedGeneralizationCache(Shared<Dict<usize, GeneralizationResult>>);

impl SharedGeneralizationCache {
    pub fn new() -> Self {
        Self(Shared::new(Dict::new()))
    }

    pub fn insert(&self, key: usize, res: GeneralizationResult) {
        self.0.borrow_mut().insert(key, res);
    }

    pub fn get(&self, key: &usize) -> Option<GeneralizationResult> {
        self.0.borrow().linear_get(key).cloned()
    }
}

/// Something that is evaluated, in a function when that is called
#[derive(Debug, Clone)]
pub struct Use {
    pub def_loc: AbsLocation,
    pub name: Str,
    /// The arguments, if it is called
    pub call: Option<Arc<FunctionArgs>>,
}

#[derive(Debug, Clone, Default)]
pub struct FunctionArgs {
    /// `None`: not known to be a function. `self` is among them.
    pub pos: Vec<Option<Function>>,
    pub kw: Vec<(Str, Option<Function>)>,
}

#[derive(Debug, Clone)]
pub enum Function {
    /// A function, another name of one, or a parameter
    Named(AbsLocation, Str),
    Body(Arc<FunctionBody>),
}

#[derive(Debug)]
pub struct FunctionBody {
    pub params: Vec<FunctionParam>,
    pub uses: Vec<Use>,
}

#[derive(Debug)]
pub struct FunctionParam {
    pub name: Option<Str>,
    pub def_loc: AbsLocation,
    pub default: Option<Function>,
}

impl Function {
    pub fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Named(l, _), Self::Named(r, _)) => l == r,
            (Self::Body(l), Self::Body(r)) => Arc::ptr_eq(l, r),
            _ => false,
        }
    }
}

#[derive(Debug, Default)]
struct RecordedFunctions {
    functions: Dict<AbsLocation, Function>,
    /// The modules out of the cycles that are recorded, as a function of theirs is called
    modules: Set<NormalizedPathBuf>,
}

/// The functions of modules in import cycles, by where they are defined
#[derive(Debug, Clone, Default)]
pub struct SharedFunctionUses(Shared<RecordedFunctions>);

impl SharedFunctionUses {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, def_loc: &AbsLocation) -> Option<Function> {
        self.0.borrow().functions.get(def_loc).cloned()
    }

    pub fn insert(&self, def_loc: AbsLocation, function: Function) {
        self.0.borrow_mut().functions.insert(def_loc, function);
    }

    /// Returns whether it was not recorded yet
    pub fn insert_module(&self, path: NormalizedPathBuf) -> bool {
        self.0.borrow_mut().modules.insert(path)
    }

    pub fn initialize(&self) {
        *self.0.borrow_mut() = RecordedFunctions::default();
    }

    pub fn remove_module(&self, path: &NormalizedPathBuf) {
        let mut recorded = self.0.borrow_mut();
        recorded
            .functions
            .retain(|def_loc, _| def_loc.module.as_ref() != Some(path));
        recorded.modules.remove(path);
    }
}
