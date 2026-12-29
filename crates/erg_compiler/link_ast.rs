use erg_common::Str;
use erg_common::config::ErgConfig;
use erg_common::dict::Dict;
use erg_common::levenshtein::get_similar_name;
use erg_common::log;
use erg_common::switch_lang;
use erg_common::traits::{Locational, Stream};

use erg_parser::ast::{
    AST, Accessor, ClassAttr, ClassDef, Expr, Identifier, Methods, Module, PatchDef,
    TypeAscription, TypeSpec,
};

use crate::error::{Failable, TyCheckError, TyCheckErrors};

/// Combine method definitions across multiple modules, specialized class contexts, etc.
#[derive(Debug, Default)]
pub struct ASTLinker {
    cfg: ErgConfig,
    // TODO: inner scope types
    pub def_root_pos_map: Dict<Str, usize>,
    /// what else is defined, and whether it is a trait: none of them takes a method block
    other_defs: Dict<Str, bool>,
    pub deps: Dict<Str, Vec<Str>>,
    pub errs: TyCheckErrors,
}

impl ASTLinker {
    pub fn new(cfg: ErgConfig) -> Self {
        Self {
            cfg,
            def_root_pos_map: Dict::new(),
            other_defs: Dict::new(),
            deps: Dict::new(),
            errs: TyCheckErrors::empty(),
        }
    }

    pub fn link(mut self, ast: AST, mode: &str) -> Failable<AST> {
        log!(info "the AST-linking process has started.");
        let mut new = vec![];
        for chunk in ast.module.into_iter() {
            match chunk {
                Expr::Def(def) => {
                    if let Some(ident) = def.sig.ident() {
                        let is_trait = matches!(
                            def.body.block.first(),
                            Some(Expr::Call(call))
                                if matches!(
                                    call.obj.get_name().map(|s| &s[..]),
                                    Some("Trait" | "Subsume")
                                )
                        );
                        self.other_defs.insert(ident.inspect().clone(), is_trait);
                    }
                    match def.body.block.first() {
                        Some(Expr::Call(call)) => {
                            match call.obj.get_name().map(|s| &s[..]) {
                                // TODO: decorator
                                Some("Class" | "Inherit" | "Inheritable") => {
                                    self.def_root_pos_map.insert(
                                        def.sig.ident().unwrap().inspect().clone(),
                                        new.len(),
                                    );
                                    let type_def = ClassDef::new(def, vec![]);
                                    new.push(Expr::ClassDef(type_def));
                                }
                                Some("Patch") => {
                                    self.def_root_pos_map.insert(
                                        def.sig.ident().unwrap().inspect().clone(),
                                        new.len(),
                                    );
                                    let type_def = PatchDef::new(def, vec![]);
                                    new.push(Expr::PatchDef(type_def));
                                }
                                _ => {
                                    new.push(Expr::Def(def));
                                }
                            }
                        }
                        _ => {
                            new.push(Expr::Def(def));
                        }
                    }
                }
                Expr::Methods(mut methods) => {
                    for attr in methods.attrs.iter_mut() {
                        match attr {
                            ClassAttr::Def(def) => {
                                def.sig.ident_mut().unwrap().vis = methods.vis.clone();
                            }
                            ClassAttr::Decl(_) | ClassAttr::Doc(_) => {}
                        }
                    }
                    match &methods.class {
                        TypeSpec::PreDeclTy(predecl) => {
                            self.link_methods(predecl.ident().into(), &mut new, methods, mode)
                        }
                        TypeSpec::TypeApp { spec, .. } => {
                            if let Some(ident) = spec.ident() {
                                self.link_methods(ident.into(), &mut new, methods, mode)
                            } else {
                                let name = methods.class.to_string();
                                self.errs.push(self.undefined_class_error(&name, &methods));
                            }
                        }
                        other => todo!("{other}"),
                    }
                }
                other => {
                    new.push(other);
                }
            }
        }
        let ast = AST::new(ast.name, Module::new(new));
        log!(info "the AST-linking process has completed:\n{}", ast);
        if self.errs.is_empty() {
            Ok(ast)
        } else {
            Err((ast, self.errs))
        }
    }

    /// ```erg
    /// C.
    ///     x: Int
    ///     f: (self: Self) -> Int
    /// ```
    /// ↓
    /// ```erg
    /// C.x: Int
    /// C.y: (self: C) -> Int
    /// ```
    fn flatten_method_decls(&mut self, new: &mut Vec<Expr>, methods: Methods) {
        let class = methods.class_as_expr.as_ref();
        for method in methods.attrs.into_iter() {
            match method {
                ClassAttr::Decl(decl) => {
                    let Expr::Accessor(Accessor::Ident(ident)) = *decl.expr else {
                        self.errs.push(TyCheckError::syntax_error(
                            self.cfg.input.clone(),
                            line!() as usize,
                            decl.expr.loc(),
                            "".into(),
                            "".into(),
                            None,
                        ));
                        continue;
                    };
                    let attr = Identifier::new(methods.vis.clone(), ident.name);
                    let expr = class.clone().attr_expr(attr);
                    let decl =
                        TypeAscription::new(expr, decl.t_spec).with_decorators(decl.decorators);
                    new.push(Expr::TypeAscription(decl));
                }
                ClassAttr::Doc(doc) => {
                    new.push(Expr::Literal(doc));
                }
                ClassAttr::Def(def) => {
                    self.errs.push(TyCheckError::syntax_error(
                        self.cfg.input.clone(),
                        line!() as usize,
                        def.loc(),
                        "".into(),
                        "".into(),
                        None,
                    ));
                }
            }
        }
    }

    fn link_methods(&mut self, name: Str, new: &mut Vec<Expr>, methods: Methods, mode: &str) {
        if let Some(pos) = self.def_root_pos_map.get(&name) {
            match new.remove(*pos) {
                Expr::ClassDef(mut class_def) => {
                    class_def.methods_list.push(methods);
                    new.insert(*pos, Expr::ClassDef(class_def));
                }
                Expr::PatchDef(mut patch_def) => {
                    patch_def.methods_list.push(methods);
                    new.insert(*pos, Expr::PatchDef(patch_def));
                }
                _ => unreachable!(),
            }
        } else if mode == "declare" {
            self.flatten_method_decls(new, methods);
        } else if let Some(&is_trait) = self.other_defs.get(&name) {
            self.errs
                .push(self.not_a_class_error(&name, is_trait, &methods));
        } else {
            self.errs.push(self.undefined_class_error(&name, &methods));
        }
    }

    /// What a method block names is defined here, but is not a class.
    fn not_a_class_error(&self, name: &str, is_trait: bool, methods: &Methods) -> TyCheckError {
        let hint = if is_trait {
            switch_lang!(
                "japanese" => format!("`{name}`はトレイトです。メソッドは`Trait`のレコードに宣言し、実装はクラスに`C|<: {name}|.`のように書いてください"),
                "simplified_chinese" => format!("`{name}`是特质。请在`Trait`的记录中声明方法，并在类中以`C|<: {name}|.`实现"),
                "traditional_chinese" => format!("`{name}`是特質。請在`Trait`的記錄中宣告方法，並在類中以`C|<: {name}|.`實現"),
                "english" => format!("`{name}` is a trait: declare the method in the record of `Trait`, and implement it for a class with `C|<: {name}|.`"),
            )
        } else {
            switch_lang!(
                "japanese" => format!("`{name}`はクラスではありません"),
                "simplified_chinese" => format!("`{name}`不是类"),
                "traditional_chinese" => format!("`{name}`不是類"),
                "english" => format!("`{name}` is not a class"),
            )
        };
        TyCheckError::method_definition_error(
            self.cfg.input.clone(),
            line!() as usize,
            methods.class.loc(),
            "".into(),
            name,
            Some(hint),
        )
    }

    /// The class a method block names is not defined in this chunk.
    ///
    /// A method block is attached to its class here, while the AST is still
    /// whole, so the definition has to be in the same chunk -- which in the
    /// REPL means the same cell. The hint says so, because the class may well
    /// exist and simply have been defined a cell ago.
    fn undefined_class_error(&self, name: &str, methods: &Methods) -> TyCheckError {
        let similar = get_similar_name(self.def_root_pos_map.keys().map(|k| &k[..]), name);
        let mut err = TyCheckError::no_var_error(
            self.cfg.input.clone(),
            line!() as usize,
            methods.class.loc(),
            "".into(),
            name,
            similar,
        );
        if similar.is_none()
            && let Some(sub) = err.core.sub_messages.first_mut()
        {
            sub.set_hint(switch_lang!(
                    "japanese" => format!("`{name}` のメソッドは `{name}` の定義と同じチャンク（REPL では同じセル）に書いてください"),
                    "simplified_chinese" => format!("`{name}` 的方法必须与 `{name}` 的定义写在同一块中（在 REPL 中即同一单元格）"),
                    "traditional_chinese" => format!("`{name}` 的方法必須與 `{name}` 的定義寫在同一塊中（在 REPL 中即同一儲存格）"),
                    "english" => format!("methods of `{name}` must be written in the same chunk as its definition (in the REPL, the same cell)"),
                ));
        }
        err
    }
}
