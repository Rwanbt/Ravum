//! Independent audit of the generated Rust backend (reference backend B).
//!
//! Every claim of `docs/audit/BACKEND-AUDIT.md` is backed here by observed
//! behaviour: programs are built as hand-made `CheckedProgram` values, generated
//! with the public `ravum_lang_codegen::generate`, compiled with the real
//! `rustc --edition 2021` and executed. Where a behaviour diverges from the
//! Ravum Core 1.0 specification, the test asserts the *observed* behaviour and
//! names the finding so the audit cannot silently turn into a wish list.
//!
//! Tests do not modify `src/`: the backend is audited as delivered.

use ravum_lang_codegen::{generate, CodegenError, GenOptions};
use ravum_lang_sema::facts::{
    CallTarget, CheckOptions, CheckedProgram, Facts, FieldInfo, FileInfo, MethodTarget, Profile,
    Resolution, StructInfo,
};
use ravum_lang_sema::types::Type as STy;
use ravum_lang_syntax::ast::{
    BinOp, Block, Expr, ExprKind, ExternBlock, ExternFn, FieldDef, FieldInit, FnItem, ImplItem,
    Item, ItemKind, LetStmt, Module, NodeId, Param, ParamKind, Pat, PatKind, Path, PathRoot,
    PathSegment, Program, Receiver, Stmt, StmtKind, StructItem, Type as AstType, TypeKind, UnOp,
    Vis,
};
use ravum_lang_syntax::span::Span;

// ---------------------------------------------------------------------------
// Hand-made checked programs (public API only).
// ---------------------------------------------------------------------------

struct B {
    next: std::cell::Cell<NodeId>,
    items: std::cell::RefCell<Vec<Item>>,
    facts: std::cell::RefCell<Facts>,
    files: Vec<FileInfo>,
}

fn span() -> Span {
    Span::new(0, 0, 3)
}

impl B {
    fn new() -> B {
        B {
            next: std::cell::Cell::new(1),
            items: std::cell::RefCell::new(Vec::new()),
            facts: std::cell::RefCell::new(Facts::default()),
            files: vec![FileInfo {
                path: "main.rv".to_string(),
                line_starts: vec![0, 10, 20, 40, 80],
            }],
        }
    }

    fn id(&self) -> NodeId {
        let id = self.next.get();
        self.next.set(id + 1);
        id
    }

    fn ident(&self, name: &str) -> ravum_lang_syntax::ast::Ident {
        ravum_lang_syntax::ast::Ident::new(name, span())
    }

    fn path(&self, names: &[&str]) -> Path {
        let id = self.id();
        let mut segments = Vec::new();
        for name in names {
            let ident = self.ident(name);
            segments.push(PathSegment {
                name: ident,
                args: Vec::new(),
            });
        }
        Path {
            id,
            root: PathRoot::Plain,
            segments,
            span: span(),
        }
    }

    fn generic_path(&self, name: &str, args: Vec<AstType>) -> Path {
        let id = self.id();
        let ident = self.ident(name);
        Path {
            id,
            root: PathRoot::Plain,
            segments: vec![PathSegment { name: ident, args }],
            span: span(),
        }
    }

    fn ty(&self, kind: TypeKind, resolved: Option<STy>) -> AstType {
        let id = self.id();
        if let Some(resolved) = resolved {
            self.facts.borrow_mut().type_nodes.insert(id, resolved);
        }
        AstType {
            id,
            kind,
            span: span(),
        }
    }

    fn named_ty(&self, name: &str, resolved: Option<STy>) -> AstType {
        let path = self.path(&[name]);
        self.ty(TypeKind::Path(path), resolved)
    }

    fn e(&self, kind: ExprKind, ty: Option<STy>) -> Expr {
        let id = self.id();
        if let Some(ty) = ty {
            self.facts.borrow_mut().expr_types.insert(id, ty);
        }
        if matches!(kind, ExprKind::SelfValue) {
            // As `typeck` does (`check_self_value`): `self` resolves to a local.
            self.facts.borrow_mut().resolutions.insert(
                id,
                Resolution::Local {
                    name: "self".to_string(),
                    mutable: false,
                    decl: span(),
                },
            );
        }
        Expr {
            id,
            kind,
            span: span(),
        }
    }

    fn p(&self, kind: PatKind, ty: Option<STy>) -> Pat {
        let id = self.id();
        if let Some(ty) = ty {
            self.facts.borrow_mut().pat_types.insert(id, ty);
        }
        Pat {
            id,
            kind,
            span: span(),
        }
    }

    fn block(&self, stmts: Vec<Stmt>, tail: Option<Expr>) -> Block {
        Block {
            id: self.id(),
            stmts,
            tail: tail.map(Box::new),
            span: span(),
        }
    }

    fn bind_pat(&self, name: &str, mutable: bool) -> Pat {
        let ident = self.ident(name);
        self.p(
            PatKind::Binding {
                mutable,
                name: ident,
            },
            None,
        )
    }

    fn var(&self, name: &str, ty: Option<STy>) -> Expr {
        let path = self.path(&[name]);
        self.facts.borrow_mut().resolutions.insert(
            path.id,
            Resolution::Local {
                name: name.to_string(),
                mutable: false,
                decl: span(),
            },
        );
        self.e(ExprKind::Path(path), ty)
    }

    fn int(&self, value: u128, ty: Option<STy>) -> Expr {
        self.e(
            ExprKind::Int {
                value,
                suffix: None,
            },
            ty,
        )
    }

    fn float(&self, text: &str, ty: Option<STy>) -> Expr {
        self.e(
            ExprKind::Float {
                text: text.to_string(),
                suffix: None,
            },
            ty,
        )
    }

    fn text(&self, value: &str) -> Expr {
        self.e(ExprKind::Str(value.to_string()), None)
    }

    fn chr(&self, value: char) -> Expr {
        self.e(ExprKind::Char(value), Some(STy::Char))
    }

    fn boolean(&self, value: bool) -> Expr {
        self.e(ExprKind::Bool(value), Some(STy::Bool))
    }

    fn unit(&self) -> Expr {
        self.e(ExprKind::Unit, Some(STy::Unit))
    }

    fn callee(&self, name: &str) -> Expr {
        let path = self.path(&[name]);
        self.e(ExprKind::Path(path), None)
    }

    fn call_free(&self, callee: &str, args: Vec<Expr>, path: &str) -> Expr {
        let callee = self.callee(callee);
        self.call_target(
            callee,
            args,
            CallTarget::BuiltinFn {
                path: path.to_string(),
            },
        )
    }

    fn call_user(&self, callee: &str, args: Vec<Expr>, item: NodeId) -> Expr {
        let callee = self.callee(callee);
        self.call_target(callee, args, CallTarget::UserFn { item })
    }

    /// A prelude constructor call (`Ok(..)`, `Err(..)`, `Some(..)`), recorded
    /// as the checker records it: a builtin call.
    fn call_prelude(&self, callee: &str, args: Vec<Expr>) -> Expr {
        let owner = if matches!(callee, "Ok" | "Err") {
            "Result"
        } else {
            "Option"
        };
        let path = format!("{owner}::{callee}");
        let callee = self.callee(callee);
        self.call_target(callee, args, CallTarget::BuiltinFn { path })
    }

    fn call_target(&self, callee: Expr, args: Vec<Expr>, target: CallTarget) -> Expr {
        let id = self.id();
        self.facts.borrow_mut().calls.insert(id, target);
        Expr {
            id,
            kind: ExprKind::Call {
                callee: Box::new(callee),
                args,
            },
            span: span(),
        }
    }

    fn method_builtin(
        &self,
        receiver: Expr,
        name: &str,
        args: Vec<Expr>,
        path: &str,
        ret: STy,
    ) -> Expr {
        self.method_target(
            receiver,
            name,
            args,
            MethodTarget::Builtin {
                path: path.to_string(),
                ret,
            },
        )
    }

    fn method_user(&self, receiver: Expr, name: &str, args: Vec<Expr>, item: NodeId) -> Expr {
        self.method_target(receiver, name, args, MethodTarget::User { item })
    }

    fn method_target(
        &self,
        receiver: Expr,
        name: &str,
        args: Vec<Expr>,
        target: MethodTarget,
    ) -> Expr {
        let method = self.ident(name);
        let id = self.id();
        self.facts.borrow_mut().methods.insert(id, target);
        Expr {
            id,
            kind: ExprKind::MethodCall {
                receiver: Box::new(receiver),
                method,
                args,
            },
            span: span(),
        }
    }

    fn let_stmt(&self, name: &str, ty: Option<AstType>, init: Expr) -> Stmt {
        let pattern = self.bind_pat(name, false);
        Stmt {
            id: self.id(),
            kind: StmtKind::Let(LetStmt {
                pat: pattern,
                ty,
                init: Some(init),
            }),
            span: span(),
        }
    }

    fn let_stmt_mut(&self, name: &str, ty: Option<AstType>, init: Expr) -> Stmt {
        let pattern = self.bind_pat(name, true);
        Stmt {
            id: self.id(),
            kind: StmtKind::Let(LetStmt {
                pat: pattern,
                ty,
                init: Some(init),
            }),
            span: span(),
        }
    }

    fn stmt(&self, expr: Expr) -> Stmt {
        Stmt {
            id: self.id(),
            kind: StmtKind::Expr { expr, semi: true },
            span: span(),
        }
    }

    fn finish(self, main: Option<NodeId>, tests: Vec<NodeId>) -> CheckedProgram {
        let root_id = self.id();
        let mut facts = self.facts.into_inner();
        facts.main_fn = main;
        facts.test_fns = tests;
        let items = self.items.into_inner();
        let program = Program {
            file: 0,
            root: Module {
                id: root_id,
                name: None,
                items,
                span: span(),
            },
        };
        let mut checked = CheckedProgram {
            program,
            facts,
            files: self.files,
            profile: Profile::Core,
        };
        publish_ownership_facts(&mut checked);
        checked
    }
}

/// A hand-assembled fixture rarely records the type of its `let` bindings.
/// `typeck` always does (annotation, else initialiser), and the ownership
/// checker reads it to decide move versus copy: record it the same way.
fn fill_let_binding_types(block: &Block, facts: &mut ravum_lang_sema::facts::Facts) {
    for statement in &block.stmts {
        let StmtKind::Let(declaration) = &statement.kind else {
            continue;
        };
        if !matches!(declaration.pat.kind, PatKind::Binding { .. })
            || facts.pat_types.contains_key(&declaration.pat.id)
        {
            continue;
        }
        let annotated = declaration
            .ty
            .as_ref()
            .and_then(|annotation| facts.type_nodes.get(&annotation.id).cloned());
        let inferred = declaration
            .init
            .as_ref()
            .and_then(|init| facts.expr_types.get(&init.id).cloned());
        if let Some(ty) = annotated.or(inferred) {
            facts.pat_types.insert(declaration.pat.id, ty);
        }
    }
}

/// Every block of a module: function bodies and the blocks nested in them.
fn collect_blocks<'a>(module: &'a Module, out: &mut Vec<&'a Block>) {
    fn in_block<'a>(block: &'a Block, out: &mut Vec<&'a Block>) {
        out.push(block);
        for statement in &block.stmts {
            match &statement.kind {
                StmtKind::Let(declaration) => {
                    if let Some(init) = &declaration.init {
                        in_expr(init, out);
                    }
                }
                StmtKind::Expr { expr, .. } => in_expr(expr, out),
            }
        }
        if let Some(tail) = &block.tail {
            in_expr(tail, out);
        }
    }
    fn in_expr<'a>(expr: &'a Expr, out: &mut Vec<&'a Block>) {
        match &expr.kind {
            ExprKind::Block(block) | ExprKind::Unsafe(block) | ExprKind::Loop { body: block } => {
                in_block(block, out);
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                in_expr(cond, out);
                in_block(then_block, out);
                if let Some(else_branch) = else_branch {
                    in_expr(else_branch, out);
                }
            }
            ExprKind::While { cond, body } => {
                in_expr(cond, out);
                in_block(body, out);
            }
            ExprKind::For { iter, body, .. } => {
                in_expr(iter, out);
                in_block(body, out);
            }
            ExprKind::Match { scrutinee, arms } => {
                in_expr(scrutinee, out);
                for arm in arms {
                    in_expr(&arm.body, out);
                }
            }
            _ => {}
        }
    }
    for item in &module.items {
        match &item.kind {
            ItemKind::Fn(function) => in_block(&function.body, out),
            ItemKind::Impl(implementation) => {
                for member in &implementation.items {
                    if let ItemKind::Fn(function) = &member.kind {
                        in_block(&function.body, out);
                    }
                }
            }
            ItemKind::Mod(inner) => collect_blocks(inner, out),
            _ => {}
        }
    }
}

/// RFC-OWN-FACTS-2: a hand-assembled fixture publishes the ownership facts the
/// way production does — by running the real checker on it — so the step-B
/// guard compares like with like instead of passing vacuously on empty tables.
fn publish_ownership_facts(checked: &mut CheckedProgram) {
    let mut blocks: Vec<&Block> = Vec::new();
    collect_blocks(&checked.program.root, &mut blocks);
    for block in blocks {
        fill_let_binding_types(block, &mut checked.facts);
    }
    let mut diagnostics = ravum_lang_sema::syntax::diag::DiagnosticBag::new();
    checked.facts.own = ravum_lang_sema::check_ownership(checked, &mut diagnostics);
}

fn make_param(b: &B, name: &str, ty: AstType) -> Param {
    let id = b.id();
    Param {
        id,
        kind: ParamKind::Binding {
            mutable: false,
            name: b.ident(name),
            ty,
        },
        span: span(),
    }
}

fn make_receiver(b: &B, receiver: Receiver) -> Param {
    let id = b.id();
    Param {
        id,
        kind: ParamKind::Receiver(receiver),
        span: span(),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_fn(
    b: &B,
    id: NodeId,
    name: &str,
    vis: Vis,
    is_test: bool,
    params: Vec<Param>,
    ret: AstType,
    body: Block,
) -> Item {
    let name = b.ident(name);
    Item {
        id,
        vis,
        kind: ItemKind::Fn(FnItem {
            name,
            generics: Vec::new(),
            params,
            ret,
            effects: None,
            body: body.into(),
            is_test,
            is_async: false,
            contracts: Vec::new(),
            span: span(),
        }),
        span: span(),
    }
}

fn i32_ty(b: &B) -> AstType {
    b.named_ty("i32", Some(STy::I32))
}

fn usize_ty(b: &B) -> AstType {
    b.named_ty("usize", Some(STy::Usize))
}

fn unit_ret(b: &B) -> AstType {
    b.ty(TypeKind::Unit, Some(STy::Unit))
}

fn result_unit_ret(b: &B) -> AstType {
    let path = b.path(&["Result"]);
    b.ty(
        TypeKind::Path(path),
        Some(STy::Result(
            Box::new(STy::Unit),
            Box::new(STy::Nominal {
                def: 900_001,
                name: "Error".to_string(),
                args: Vec::new(),
            }),
        )),
    )
}

fn ok_unit(b: &B) -> Expr {
    let unit = b.unit();
    b.call_prelude("Ok", vec![unit])
}

fn println_expr(b: &B, argument: Expr) -> Expr {
    b.call_free("println", vec![argument], "std::io::println")
}

fn println_text(b: &B, text: &str) -> Stmt {
    let value = b.text(text);
    let call = println_expr(b, value);
    b.stmt(call)
}

/// `println(&value.to_string())` for a `Display` value of the given owner type.
fn println_value(b: &B, value: Expr, owner: &str) -> Stmt {
    let path = format!("{owner}::to_string");
    let text = b.method_builtin(value, "to_string", Vec::new(), &path, STy::String);
    let borrowed = b.e(
        ExprKind::Unary {
            op: UnOp::Ref,
            expr: Box::new(text),
        },
        Some(STy::Ref {
            mutable: false,
            inner: Box::new(STy::String),
        }),
    );
    let call = println_expr(b, borrowed);
    b.stmt(call)
}

fn gen(checked: &CheckedProgram) -> String {
    generate(checked, &GenOptions::default()).expect("code generation must succeed")
}

fn gen_with(checked: &CheckedProgram, options: &GenOptions) -> String {
    generate(checked, options).expect("code generation must succeed")
}

fn gen_err(checked: &CheckedProgram) -> CodegenError {
    generate(checked, &GenOptions::default()).expect_err("code generation must fail")
}

// ---------------------------------------------------------------------------
// rustc harness: compile and run the generated file for real.
// ---------------------------------------------------------------------------

fn rustc_available() -> bool {
    match std::process::Command::new("rustc")
        .arg("--version")
        .output()
    {
        Ok(output) => output.status.success(),
        Err(_) => false,
    }
}

struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.subsec_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "ravum-audit-{}-{}-{}-{}",
            std::process::id(),
            unique,
            nanos,
            label
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("cannot create the temporary directory");
        TempDir { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct Built {
    _dir: TempDir,
    binary: std::path::PathBuf,
}

/// Compile the generated Rust. `overflow_checks` mirrors the CLI choice
/// (`Some(true)` = `-C overflow-checks=on`); `Some(false)` documents what a
/// build that drops the flag would do.
fn compile(code: &str, label: &str, overflow_checks: Option<bool>) -> Result<Built, String> {
    let dir = TempDir::new(label);
    let source = dir.path.join("program.rs");
    std::fs::write(&source, code).expect("cannot write the generated program");
    let binary = dir.path.join(if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    });
    let mut command = std::process::Command::new("rustc");
    command.arg("--edition").arg("2021");
    match overflow_checks {
        Some(true) => {
            command.arg("-C").arg("overflow-checks=on");
        }
        Some(false) => {
            command.arg("-C").arg("overflow-checks=off");
        }
        None => {}
    }
    let output = command
        .arg("-o")
        .arg(&binary)
        .arg(&source)
        .output()
        .expect("cannot run rustc");
    if output.status.success() {
        Ok(Built { _dir: dir, binary })
    } else {
        Err(String::from_utf8_lossy(&output.stderr).to_string())
    }
}

fn must_compile(code: &str, label: &str) -> Built {
    match compile(code, label, Some(true)) {
        Ok(built) => built,
        Err(stderr) => panic!("rustc rejected `{label}`:\n{stderr}\n--- generated ---\n{code}"),
    }
}

fn run(binary: &std::path::Path, args: &[&str]) -> (String, String, i32) {
    let output = std::process::Command::new(binary)
        .args(args)
        .output()
        .expect("cannot run the compiled program");
    (
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
        output.status.code().unwrap_or(-1),
    )
}

fn skip(label: &str) -> bool {
    if rustc_available() {
        return false;
    }
    eprintln!("SKIP {label}: rustc not available");
    true
}

// ---------------------------------------------------------------------------
// Real-source harness: write a package, load it, check it, generate the Rust.
//
// The structural tests below build hand-made `CheckedProgram`s; the divergence
// regressions (P0-A) need the *real* frontend so the case under test is the one
// the CLI accepts, not a hand-written approximation of it.
// ---------------------------------------------------------------------------

fn generate_source(label: &str, source: &str) -> String {
    checked_from_source(label, source, &GenOptions::default(), false)
}

/// For a program written to panic on a constant: the checker warns about it
/// (DIAG-1.11), and about nothing else.
fn generate_panicking_source(label: &str, source: &str) -> String {
    checked_from_source(label, source, &GenOptions::default(), true)
}

fn generate_source_with(label: &str, source: &str, options: &GenOptions) -> String {
    checked_from_source(label, source, options, false)
}

/// The checker's diagnostic codes for a one-file package, for audits whose
/// program must be refused before generation.
fn checker_codes(label: &str, source: &str) -> Vec<String> {
    let dir = TempDir::new(label);
    let manifest =
        format!("[package]\nname = \"{label}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n");
    std::fs::write(dir.path.join("ravum.toml"), manifest).expect("cannot write the manifest");
    let src = dir.path.join("src");
    std::fs::create_dir_all(&src).expect("cannot create the package source directory");
    std::fs::write(src.join("main.rv"), source).expect("cannot write the Ravum source");
    let loaded = ravum_lang_sema::loader::load_package_with_options(
        &dir.path,
        &ravum_lang_sema::loader::LoadOptions {
            locked: false,
            overrides: std::collections::BTreeMap::new(),
            ..Default::default()
        },
    );
    assert!(
        loaded.diags.is_empty(),
        "loader diagnostics for `{label}`:\n{}",
        loaded.diags.render(&loaded.sources)
    );
    let program = loaded
        .program
        .expect("the loader produced no program for a valid package");
    let checked = ravum_lang_sema::check(
        &program,
        &loaded.sources,
        &CheckOptions {
            profile: Profile::Core,
            edition: ravum_lang_syntax::LANGUAGE_EDITION.to_string(),
        },
    );
    let _ = std::fs::remove_dir_all(&dir.path);
    assert!(
        checked.checked.is_none() || !checked.diags.is_empty(),
        "a refused program must carry a diagnostic"
    );
    checked.diags.iter().map(|d| d.code.to_string()).collect()
}

fn checked_from_source(label: &str, source: &str, options: &GenOptions, panics: bool) -> String {
    let dir = TempDir::new(label);
    let manifest =
        format!("[package]\nname = \"{label}\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n");
    std::fs::write(dir.path.join("ravum.toml"), manifest).expect("cannot write the manifest");
    let src = dir.path.join("src");
    std::fs::create_dir_all(&src).expect("cannot create the package source directory");
    std::fs::write(src.join("main.rv"), source).expect("cannot write the Ravum source");
    let loaded = ravum_lang_sema::loader::load_package_with_options(
        &dir.path,
        &ravum_lang_sema::loader::LoadOptions {
            locked: false,
            overrides: std::collections::BTreeMap::new(),
            ..Default::default()
        },
    );
    assert!(
        loaded.diags.is_empty(),
        "loader diagnostics for `{label}`:\n{}",
        loaded.diags.render(&loaded.sources)
    );
    let program = loaded
        .program
        .expect("the loader produced no program for a valid package");
    let checked = ravum_lang_sema::check(
        &program,
        &loaded.sources,
        &CheckOptions {
            profile: Profile::Core,
            edition: ravum_lang_syntax::LANGUAGE_EDITION.to_string(),
        },
    );
    assert!(
        checked
            .diags
            .iter()
            .all(|d| panics && d.code == ravum_lang_syntax::diag::CERTAIN_PANIC_CODE),
        "checker diagnostics for `{label}`:\n{}",
        checked.diags.render(&loaded.sources)
    );
    let checked = checked
        .checked
        .expect("the checker produced no CheckedProgram");
    let code = generate(&checked, options).expect("code generation must succeed");
    let _ = std::fs::remove_dir_all(&dir.path);
    code
}

// ---------------------------------------------------------------------------
// A representative program shared by the structural tests.
// ---------------------------------------------------------------------------

struct Sample {
    checked: CheckedProgram,
}

fn sample_program() -> Sample {
    let b = B::new();

    // struct Point { pub x: i32 }
    let point_id = b.id();
    let point_ty = STy::Nominal {
        def: point_id,
        name: "Point".to_string(),
        args: Vec::new(),
    };
    let x_ty = i32_ty(&b);
    let point_name = b.ident("Point");
    let x_name = b.ident("x");
    let field_id = b.id();
    let struct_item = Item {
        id: point_id,
        vis: Vis::Public(span()),
        kind: ItemKind::Struct(StructItem {
            name: point_name,
            generics: Vec::new(),
            invariants: Vec::new(),
            fields: vec![FieldDef {
                id: field_id,
                vis: Vis::Public(span()),
                name: x_name,
                ty: x_ty,
                span: span(),
            }],
            span: span(),
        }),
        span: span(),
    };
    b.items.borrow_mut().push(struct_item);
    b.facts.borrow_mut().structs.insert(
        point_id,
        StructInfo {
            item: point_id,
            rust_path: "crate::Point".to_string(),
            name: "Point".to_string(),
            generics: Vec::new(),
            fields: vec![FieldInfo {
                name: "x".to_string(),
                rust_name: "x".to_string(),
                ty: STy::I32,
                public: true,
            }],
            is_copy: false,
            invariants: Vec::new(),
        },
    );

    // impl Point { fn get(&self) -> i32 { self.x } }
    let get_id = b.id();
    let self_value = b.e(
        ExprKind::SelfValue,
        // `&self`: as `typeck` records it, the receiver is a reference.
        Some(STy::Ref {
            mutable: false,
            inner: Box::new(point_ty.clone()),
        }),
    );
    let x_field = b.ident("x");
    let field_expr = b.e(
        ExprKind::Field {
            base: Box::new(self_value),
            name: x_field,
        },
        Some(STy::I32),
    );
    let get_body = b.block(Vec::new(), Some(field_expr));
    let get_ret = i32_ty(&b);
    let receiver = make_receiver(&b, Receiver::Shared);
    let get_item = make_fn(
        &b,
        get_id,
        "get",
        Vis::Public(span()),
        false,
        vec![receiver],
        get_ret,
        get_body,
    );
    let self_ty = b.named_ty("Point", Some(point_ty.clone()));
    let impl_item = Item {
        id: b.id(),
        vis: Vis::Private,
        kind: ItemKind::Impl(ImplItem {
            generics: Vec::new(),
            self_ty,
            items: vec![get_item],
            span: span(),
        }),
        span: span(),
    };
    b.items.borrow_mut().push(impl_item);

    // fn main() -> Result<(), Error>
    let main_id = b.id();
    let annotation = b.named_ty("Point", Some(point_ty.clone()));
    let literal_path = b.path(&["Point"]);
    b.facts
        .borrow_mut()
        .resolutions
        .insert(literal_path.id, Resolution::Item { item: point_id });
    let field_init_name = b.ident("x");
    let seven = b.int(7, Some(STy::I32));
    let literal = b.e(
        ExprKind::StructLit {
            path: literal_path,
            fields: vec![FieldInit {
                name: field_init_name,
                value: seven,
            }],
        },
        Some(point_ty.clone()),
    );
    let point_let = b.let_stmt("p", Some(annotation), literal);

    let receiver_p = b.var("p", Some(point_ty.clone()));
    let get_call = b.method_user(receiver_p, "get", Vec::new(), get_id);
    let int_annotation = i32_ty(&b);
    let value_let = b.let_stmt("v", Some(int_annotation), get_call);

    let receiver_v = b.var("v", Some(STy::I32));
    let to_string = b.method_builtin(
        receiver_v,
        "to_string",
        Vec::new(),
        "i32::to_string",
        STy::String,
    );
    let string_annotation = b.named_ty("String", Some(STy::String));
    let text_let = b.let_stmt("s", Some(string_annotation), to_string);

    let receiver_s = b.var("s", Some(STy::String));
    let print_call = b.call_free("println", vec![receiver_s], "std::io::println");
    let print_stmt = b.stmt(print_call);
    let tail = ok_unit(&b);
    let body = b.block(vec![point_let, value_let, text_let, print_stmt], Some(tail));
    let main_ret = result_unit_ret(&b);
    let main_item = make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    );
    b.items.borrow_mut().push(main_item);

    Sample {
        checked: b.finish(Some(main_id), Vec::new()),
    }
}

// ---------------------------------------------------------------------------
// 1. Structural guarantees: safe output, deterministic output.
// ---------------------------------------------------------------------------

#[test]
fn audit_generated_file_is_safe_no_unsafe_constructs() {
    let code = gen(&sample_program().checked);
    assert!(
        code.contains("#![forbid(unsafe_code)]"),
        "the generated crate must forbid unsafe code"
    );
    for forbidden in [
        "unsafe fn",
        "unsafe {",
        "transmute(",
        "*const ",
        "*mut ",
        "as *const",
        "as *mut",
        "std::ptr",
        "wrapping_add(",
        "wrapping_sub(",
        "wrapping_mul(",
    ] {
        assert!(
            !code.contains(forbidden),
            "generated code must not contain `{forbidden}`"
        );
    }
    // The runtime prelude is embedded and is safe as well.
    assert!(code.contains("pub struct Error"));
    // Audit markers are present.
    assert!(code.contains("// rv: main.rv:1"));
}

#[test]
fn audit_generated_output_is_deterministic() {
    let sample = sample_program();
    let first = gen(&sample.checked);
    let second = gen(&sample.checked);
    assert_eq!(first, second, "two generations of the same input differ");
    let third = gen_with(&sample.checked, &GenOptions::default());
    assert_eq!(first, third);
    // Marker placement is driven by options only.
    let options = GenOptions {
        source_comments: false,
        ..Default::default()
    };
    let without_markers = gen_with(&sample.checked, &options);
    assert!(!without_markers.contains("// rv:"));
    assert_eq!(without_markers, gen_with(&sample.checked, &options));
}

// ---------------------------------------------------------------------------
// 2. Fail-closed behaviour when a required fact is missing.
// ---------------------------------------------------------------------------

#[test]
fn audit_missing_required_facts_are_errors_not_guesses() {
    // A call target.
    let sample = sample_program();
    let mut checked = sample.checked.clone();
    assert!(!checked.facts.calls.is_empty());
    checked.facts.calls.pop_first();
    let error = gen_err(&checked);
    assert!(
        error.message.contains("missing call fact"),
        "unexpected error: {}",
        error.message
    );

    // A method target.
    let sample = sample_program();
    let mut checked = sample.checked.clone();
    checked.facts.methods.pop_first();
    let error = gen_err(&checked);
    assert!(
        error.message.contains("missing method fact"),
        "unexpected error: {}",
        error.message
    );

    // A path resolution.
    let sample = sample_program();
    let mut checked = sample.checked.clone();
    checked.facts.resolutions.clear();
    let error = gen_err(&checked);
    assert!(
        error.message.contains("missing resolution fact"),
        "unexpected error: {}",
        error.message
    );

    // A resolved nominal type.
    let sample = sample_program();
    let mut checked = sample.checked.clone();
    checked.facts.type_nodes.clear();
    let error = gen_err(&checked);
    assert!(
        error.message.contains("missing resolved type")
            || error.message.contains("cannot resolve nominal type"),
        "unexpected error: {}",
        error.message
    );
}

#[test]
fn audit_missing_literal_type_falls_back_to_rust_defaults_that_match_ravum() {
    // Documented fail-open path: when `Facts::expr_types` has no entry for a
    // literal, no suffix is emitted and Rust infers its default. Ravum Core 1.0
    // defaults are the same (i32 / f64, §3.2), so the behaviour is identical;
    // a checker that inferred another literal type must provide the fact.
    let b = B::new();
    let main_id = b.id();
    let int_literal = b.int(5, None);
    let int_let = b.let_stmt("x", None, int_literal);
    let float_literal = b.float("1.5", None);
    let float_let = b.let_stmt("y", None, float_literal);
    let x_value = b.var("x", None);
    let print_x = println_value(&b, x_value, "i32");
    let y_value = b.var("y", None);
    let print_y = println_value(&b, y_value, "f64");
    let tail = ok_unit(&b);
    let body = b.block(vec![int_let, float_let, print_x, print_y], Some(tail));
    let main_ret = result_unit_ret(&b);
    let main_item = make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    );
    b.items.borrow_mut().push(main_item);
    let checked = b.finish(Some(main_id), Vec::new());

    let code = gen(&checked);
    assert!(
        code.contains("let x = 5;"),
        "unexpected literal form:\n{code}"
    );
    if skip("audit_missing_literal_type_falls_back_to_rust_defaults_that_match_ravum") {
        return;
    }
    let built = must_compile(&code, "literal-defaults");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "5\n1.5\n", "stderr: {stderr}");
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 3. Integer overflow: runtime panic under `-C overflow-checks=on`,
//    silent wrap when the flag is dropped (documented dependency, F1).
// ---------------------------------------------------------------------------

fn overflow_program() -> CheckedProgram {
    let b = B::new();
    let main_id = b.id();

    // let argc: usize = rv_args().len();
    let args_call = b.call_free("args", Vec::new(), "std::env::args");
    let len_call = b.method_builtin(args_call, "len", Vec::new(), "Vec::len", STy::Usize);
    let argc_ty = usize_ty(&b);
    let argc_let = b.let_stmt("argc", Some(argc_ty), len_call);

    // let base: i32 = argc as i32;
    let argc_value = b.var("argc", Some(STy::Usize));
    let cast_ty = i32_ty(&b);
    let cast = b.e(
        ExprKind::Cast {
            expr: Box::new(argc_value),
            ty: cast_ty,
        },
        Some(STy::I32),
    );
    let base_ty = i32_ty(&b);
    let base_let = b.let_stmt("base", Some(base_ty), cast);

    // let total: i32 = base + 2147483647;  (runtime operand => runtime overflow)
    let base_value = b.var("base", Some(STy::I32));
    let max = b.int(2147483647, Some(STy::I32));
    let add = b.e(
        ExprKind::Binary {
            op: BinOp::Add,
            lhs: Box::new(base_value),
            rhs: Box::new(max),
        },
        Some(STy::I32),
    );
    let total_ty = i32_ty(&b);
    let total_let = b.let_stmt("total", Some(total_ty), add);
    let total_value = b.var("total", Some(STy::I32));
    let print_total = println_value(&b, total_value, "i32");

    let tail = ok_unit(&b);
    let body = b.block(vec![argc_let, base_let, total_let, print_total], Some(tail));
    let main_ret = result_unit_ret(&b);
    let main_item = make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    );
    b.items.borrow_mut().push(main_item);
    b.finish(Some(main_id), Vec::new())
}

#[test]
fn audit_integer_overflow_panics_only_with_overflow_checks() {
    if skip("audit_integer_overflow_panics_only_with_overflow_checks") {
        return;
    }
    let code = gen(&overflow_program());

    // CLI contract: `-C overflow-checks=on`.
    let built = must_compile(&code, "overflow-on");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "", "no value must be printed: {stdout}");
    assert_eq!(
        stderr, "panic: attempt to add with overflow\n  --> main.rv:1\n",
        "unexpected panic payload: {stderr}"
    );
    assert_eq!(status, 1, "panic must exit with code 1");

    // F1: the emitted file does not pin overflow checks. A build that drops the
    // flag (e.g. `rustc -O`, where debug assertions are off) wraps silently.
    let built = compile(&code, "overflow-off", Some(false))
        .unwrap_or_else(|stderr| panic!("rustc rejected the same file with checks off:\n{stderr}"));
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "stderr: {stderr}");
    assert_eq!(
        stdout, "-2147483648\n",
        "without overflow checks Rust wraps (documented divergence)"
    );
}

// ---------------------------------------------------------------------------
// 4. F2: constant-foldable panics are rejected at compile time by rustc's
//    deny-by-default lints, although Ravum specifies a runtime panic.
// ---------------------------------------------------------------------------

#[test]
fn audit_constant_foldable_panics_are_runtime_panics() {
    if skip("audit_constant_foldable_panics_are_runtime_panics") {
        return;
    }

    // Addition overflow with constant operands.
    let code = {
        let b = B::new();
        let main_id = b.id();
        let max_ty = i32_ty(&b);
        let max_literal = b.int(2147483647, Some(STy::I32));
        let max_let = b.let_stmt("max", Some(max_ty), max_literal);
        let max_value = b.var("max", Some(STy::I32));
        let one = b.int(1, Some(STy::I32));
        let add = b.e(
            ExprKind::Binary {
                op: BinOp::Add,
                lhs: Box::new(max_value),
                rhs: Box::new(one),
            },
            Some(STy::I32),
        );
        let over_ty = i32_ty(&b);
        let over_let = b.let_stmt("over", Some(over_ty), add);
        let over_value = b.var("over", Some(STy::I32));
        let print_over = println_value(&b, over_value, "i32");
        let tail = ok_unit(&b);
        let body = b.block(vec![max_let, over_let, print_over], Some(tail));
        let main_ret = result_unit_ret(&b);
        b.items.borrow_mut().push(make_fn(
            &b,
            main_id,
            "main",
            Vis::Private,
            false,
            Vec::new(),
            main_ret,
            body,
        ));
        gen(&b.finish(Some(main_id), Vec::new()))
    };
    // The generated crate allows `arithmetic_overflow`, so the operation
    // compiles and panics at run time, as Ravum §3.3 requires (audit finding F2
    // fixed).
    let built = must_compile(&code, "const-add-overflow");
    let (_stdout, stderr, status) = run(&built.binary, &[]);
    assert!(
        stderr.contains("attempt to add with overflow") || stderr.contains("overflow"),
        "expected a runtime overflow panic, got: {stderr}"
    );
    assert_eq!(status, 1, "overflow panic must exit 1: {stderr}");

    // Array index provably out of bounds.
    let code = {
        let b = B::new();
        let main_id = b.id();
        let element = i32_ty(&b);
        let len = b.int(3, Some(STy::Usize));
        let array_ty = b.ty(
            TypeKind::Array {
                elem: Box::new(element),
                len: Box::new(len),
            },
            Some(STy::Array {
                elem: Box::new(STy::I32),
                len: 3,
            }),
        );
        let one = b.int(1, Some(STy::I32));
        let two = b.int(2, Some(STy::I32));
        let three = b.int(3, Some(STy::I32));
        let array = b.e(
            ExprKind::Array(vec![one, two, three]),
            Some(STy::Array {
                elem: Box::new(STy::I32),
                len: 3,
            }),
        );
        let array_let = b.let_stmt("a", Some(array_ty), array);
        let base = b.var(
            "a",
            Some(STy::Array {
                elem: Box::new(STy::I32),
                len: 3,
            }),
        );
        let index = b.int(5, Some(STy::Usize));
        let indexed = b.e(
            ExprKind::Index {
                base: Box::new(base),
                index: Box::new(index),
            },
            Some(STy::I32),
        );
        let print_indexed = println_value(&b, indexed, "i32");
        let tail = ok_unit(&b);
        let body = b.block(vec![array_let, print_indexed], Some(tail));
        let main_ret = result_unit_ret(&b);
        b.items.borrow_mut().push(make_fn(
            &b,
            main_id,
            "main",
            Vis::Private,
            false,
            Vec::new(),
            main_ret,
            body,
        ));
        gen(&b.finish(Some(main_id), Vec::new()))
    };
    // Constant out-of-bounds index: allowed by `unconditional_panic`, panics at
    // run time with exit 1.
    let built = must_compile(&code, "const-index-oob");
    let (_stdout, stderr, status) = run(&built.binary, &[]);
    assert!(
        stderr.contains("index out of bounds") || stderr.contains("panic"),
        "expected a runtime index panic, got: {stderr}"
    );
    assert_eq!(status, 1, "index panic must exit 1: {stderr}");
}

// ---------------------------------------------------------------------------
// 5. Float display: Rust shortest round-trip formatting.
// ---------------------------------------------------------------------------

#[test]
fn audit_float_display_negative_zero_nan_infinity() {
    if skip("audit_float_display_negative_zero_nan_infinity") {
        return;
    }
    let b = B::new();
    let main_id = b.id();

    let zero_float = b.float("0.0", Some(STy::F64));
    let zero_ty = b.named_ty("f64", Some(STy::F64));
    let zero_let = b.let_stmt("zero", Some(zero_ty), zero_float);

    let neg_float = b.float("0.0", Some(STy::F64));
    let negative = b.e(
        ExprKind::Unary {
            op: UnOp::Neg,
            expr: Box::new(neg_float),
        },
        Some(STy::F64),
    );
    let neg_ty = b.named_ty("f64", Some(STy::F64));
    let neg_let = b.let_stmt("negative_zero", Some(neg_ty), negative);

    let one_float = b.float("1.0", Some(STy::F64));
    let three_float = b.float("3.0", Some(STy::F64));
    let third = b.e(
        ExprKind::Binary {
            op: BinOp::Div,
            lhs: Box::new(one_float),
            rhs: Box::new(three_float),
        },
        Some(STy::F64),
    );
    let third_ty = b.named_ty("f64", Some(STy::F64));
    let third_let = b.let_stmt("third", Some(third_ty), third);

    let zero_a = b.var("zero", Some(STy::F64));
    let zero_b = b.var("zero", Some(STy::F64));
    let nan = b.e(
        ExprKind::Binary {
            op: BinOp::Div,
            lhs: Box::new(zero_a),
            rhs: Box::new(zero_b),
        },
        Some(STy::F64),
    );
    let nan_ty = b.named_ty("f64", Some(STy::F64));
    let nan_let = b.let_stmt("nan", Some(nan_ty), nan);

    let one_inf = b.float("1.0", Some(STy::F64));
    let zero_inf = b.var("zero", Some(STy::F64));
    let infinity = b.e(
        ExprKind::Binary {
            op: BinOp::Div,
            lhs: Box::new(one_inf),
            rhs: Box::new(zero_inf),
        },
        Some(STy::F64),
    );
    let infinity_ty = b.named_ty("f64", Some(STy::F64));
    let infinity_let = b.let_stmt("infinity", Some(infinity_ty), infinity);

    let one_ninf = b.float("1.0", Some(STy::F64));
    let negative_one = b.e(
        ExprKind::Unary {
            op: UnOp::Neg,
            expr: Box::new(one_ninf),
        },
        Some(STy::F64),
    );
    let zero_ninf = b.var("zero", Some(STy::F64));
    let negative_infinity = b.e(
        ExprKind::Binary {
            op: BinOp::Div,
            lhs: Box::new(negative_one),
            rhs: Box::new(zero_ninf),
        },
        Some(STy::F64),
    );
    let negative_infinity_ty = b.named_ty("f64", Some(STy::F64));
    let negative_infinity_let = b.let_stmt(
        "negative_infinity",
        Some(negative_infinity_ty),
        negative_infinity,
    );

    let big_float = b.float("1e20", Some(STy::F64));
    let big_ty = b.named_ty("f64", Some(STy::F64));
    let big_let = b.let_stmt("big", Some(big_ty), big_float);

    let mut statements = vec![
        zero_let,
        neg_let,
        third_let,
        nan_let,
        infinity_let,
        negative_infinity_let,
        big_let,
    ];
    for name in [
        "negative_zero",
        "third",
        "nan",
        "infinity",
        "negative_infinity",
        "big",
    ] {
        let value = b.var(name, Some(STy::F64));
        statements.push(println_value(&b, value, "f64"));
    }
    let tail = ok_unit(&b);
    let body = b.block(statements, Some(tail));
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    let checked = b.finish(Some(main_id), Vec::new());

    let code = gen(&checked);
    let built = must_compile(&code, "float-display");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "-0\n0.3333333333333333\nNaN\ninf\n-inf\n100000000000000000000\n",
        "Rust shortest-round-trip Display (stderr: {stderr})"
    );
    assert_eq!(status, 0, "IEEE-754 NaN/infinity must not trap: {stderr}");
}

// ---------------------------------------------------------------------------
// 6. Evaluation order: call arguments and binary operands, short-circuit.
// ---------------------------------------------------------------------------

fn tick_fn(b: &B) -> NodeId {
    // fn tick(label: i32) -> i32 { println(&label.to_string()); label }
    let tick_id = b.id();
    let label_ty = i32_ty(b);
    let param = make_param(b, "label", label_ty);
    let label_value = b.var("label", Some(STy::I32));
    let print = println_value(b, label_value, "i32");
    let tail = b.var("label", Some(STy::I32));
    let body = b.block(vec![print], Some(tail));
    let ret = i32_ty(b);
    let item = make_fn(
        b,
        tick_id,
        "tick",
        Vis::Private,
        false,
        vec![param],
        ret,
        body,
    );
    b.items.borrow_mut().push(item);
    tick_id
}

#[test]
fn audit_evaluation_order_is_left_to_right_and_short_circuits() {
    if skip("audit_evaluation_order_is_left_to_right_and_short_circuits") {
        return;
    }
    let b = B::new();
    let tick_id = tick_fn(&b);
    let main_id = b.id();

    // fn two(a: i32, b: i32) -> i32 { a + b }
    let two_id = b.id();
    let a_ty = i32_ty(&b);
    let b_ty = i32_ty(&b);
    let param_a = make_param(&b, "a", a_ty);
    let param_b = make_param(&b, "b", b_ty);
    let a_value = b.var("a", Some(STy::I32));
    let b_value = b.var("b", Some(STy::I32));
    let sum = b.e(
        ExprKind::Binary {
            op: BinOp::Add,
            lhs: Box::new(a_value),
            rhs: Box::new(b_value),
        },
        Some(STy::I32),
    );
    let two_body = b.block(Vec::new(), Some(sum));
    let two_ret = i32_ty(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        two_id,
        "two",
        Vis::Private,
        false,
        vec![param_a, param_b],
        two_ret,
        two_body,
    ));

    let mut statements = Vec::new();
    // let sum: i32 = two(tick(1), tick(2));
    let tick_one = b.call_user("tick", vec![b.int(1, Some(STy::I32))], tick_id);
    let tick_two = b.call_user("tick", vec![b.int(2, Some(STy::I32))], tick_id);
    let two_call = b.call_user("two", vec![tick_one, tick_two], two_id);
    let sum_ty = i32_ty(&b);
    statements.push(b.let_stmt("sum", Some(sum_ty), two_call));
    let sum_value = b.var("sum", Some(STy::I32));
    statements.push(println_value(&b, sum_value, "i32"));

    // Short-circuit: the RHS must not run for `false && _` and `true || _`.
    let false_rhs = {
        let tick = b.call_user("tick", vec![b.int(3, Some(STy::I32))], tick_id);
        let zero = b.int(0, Some(STy::I32));
        b.e(
            ExprKind::Binary {
                op: BinOp::Gt,
                lhs: Box::new(tick),
                rhs: Box::new(zero),
            },
            Some(STy::Bool),
        )
    };
    let short_and = b.e(
        ExprKind::Binary {
            op: BinOp::And,
            lhs: Box::new(b.boolean(false)),
            rhs: Box::new(false_rhs),
        },
        Some(STy::Bool),
    );
    let bool_ty = b.named_ty("bool", Some(STy::Bool));
    statements.push(b.let_stmt("skipped_and", Some(bool_ty), short_and));

    let true_rhs = {
        let tick = b.call_user("tick", vec![b.int(4, Some(STy::I32))], tick_id);
        let zero = b.int(0, Some(STy::I32));
        b.e(
            ExprKind::Binary {
                op: BinOp::Gt,
                lhs: Box::new(tick),
                rhs: Box::new(zero),
            },
            Some(STy::Bool),
        )
    };
    let short_or = b.e(
        ExprKind::Binary {
            op: BinOp::Or,
            lhs: Box::new(b.boolean(true)),
            rhs: Box::new(true_rhs),
        },
        Some(STy::Bool),
    );
    let bool_ty = b.named_ty("bool", Some(STy::Bool));
    statements.push(b.let_stmt("skipped_or", Some(bool_ty), short_or));

    // Evaluated RHS of `&&`: tick(5) runs.
    let evaluated_rhs = {
        let tick = b.call_user("tick", vec![b.int(5, Some(STy::I32))], tick_id);
        let zero = b.int(0, Some(STy::I32));
        b.e(
            ExprKind::Binary {
                op: BinOp::Gt,
                lhs: Box::new(tick),
                rhs: Box::new(zero),
            },
            Some(STy::Bool),
        )
    };
    let evaluated_and = b.e(
        ExprKind::Binary {
            op: BinOp::And,
            lhs: Box::new(b.boolean(true)),
            rhs: Box::new(evaluated_rhs),
        },
        Some(STy::Bool),
    );
    let bool_ty = b.named_ty("bool", Some(STy::Bool));
    statements.push(b.let_stmt("evaluated_and", Some(bool_ty), evaluated_and));

    // Binary operands: tick(6) then tick(7).
    let left = b.call_user("tick", vec![b.int(6, Some(STy::I32))], tick_id);
    let right = b.call_user("tick", vec![b.int(7, Some(STy::I32))], tick_id);
    let difference = b.e(
        ExprKind::Binary {
            op: BinOp::Sub,
            lhs: Box::new(left),
            rhs: Box::new(right),
        },
        Some(STy::I32),
    );
    let difference_ty = i32_ty(&b);
    statements.push(b.let_stmt("difference", Some(difference_ty), difference));
    let difference_value = b.var("difference", Some(STy::I32));
    statements.push(println_value(&b, difference_value, "i32"));

    let tail = ok_unit(&b);
    let body = b.block(statements, Some(tail));
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    let checked = b.finish(Some(main_id), Vec::new());

    let code = gen(&checked);
    let built = must_compile(&code, "evaluation-order");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "1\n2\n3\n5\n6\n7\n-1\n",
        "arguments/operands left-to-right and `&&`/`||` short-circuit (stderr: {stderr})"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 7. F3: assignment evaluates the value before the place (Rust rule), while
//    Ravum §3.3 states left-to-right evaluation.
// ---------------------------------------------------------------------------

#[test]
fn audit_assignment_evaluates_rhs_before_place() {
    if skip("audit_assignment_evaluates_rhs_before_place") {
        return;
    }
    let b = B::new();
    let main_id = b.id();

    // fn idx() -> usize { println("idx"); 0 }
    let idx_id = b.id();
    let print_idx = println_text(&b, "idx");
    let zero_usize = b.int(0, Some(STy::Usize));
    let idx_body = b.block(vec![print_idx], Some(zero_usize));
    let idx_ret = usize_ty(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        idx_id,
        "idx",
        Vis::Private,
        false,
        Vec::new(),
        idx_ret,
        idx_body,
    ));

    // fn val() -> i32 { println("val"); 9 }
    let val_id = b.id();
    let print_val = println_text(&b, "val");
    let nine = b.int(9, Some(STy::I32));
    let val_body = b.block(vec![print_val], Some(nine));
    let val_ret = i32_ty(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        val_id,
        "val",
        Vis::Private,
        false,
        Vec::new(),
        val_ret,
        val_body,
    ));

    // let mut a: [i32; 1] = [0];
    let element = i32_ty(&b);
    let len = b.int(1, Some(STy::Usize));
    let array_ty = b.ty(
        TypeKind::Array {
            elem: Box::new(element),
            len: Box::new(len),
        },
        Some(STy::Array {
            elem: Box::new(STy::I32),
            len: 1,
        }),
    );
    let zero_value = b.int(0, Some(STy::I32));
    let array = b.e(
        ExprKind::Array(vec![zero_value]),
        Some(STy::Array {
            elem: Box::new(STy::I32),
            len: 1,
        }),
    );
    let array_let = b.let_stmt_mut("a", Some(array_ty), array);

    // a[idx()] = val();
    let target = {
        let base = b.var(
            "a",
            Some(STy::Array {
                elem: Box::new(STy::I32),
                len: 1,
            }),
        );
        let index = b.call_user("idx", Vec::new(), idx_id);
        b.e(
            ExprKind::Index {
                base: Box::new(base),
                index: Box::new(index),
            },
            Some(STy::I32),
        )
    };
    let value = b.call_user("val", Vec::new(), val_id);
    let assign = b.e(
        ExprKind::Assign {
            target: Box::new(target),
            value: Box::new(value),
        },
        Some(STy::Unit),
    );
    let assign_stmt = b.stmt(assign);

    let first = {
        let base = b.var(
            "a",
            Some(STy::Array {
                elem: Box::new(STy::I32),
                len: 1,
            }),
        );
        let index = b.int(0, Some(STy::Usize));
        b.e(
            ExprKind::Index {
                base: Box::new(base),
                index: Box::new(index),
            },
            Some(STy::I32),
        )
    };
    let print_first = println_value(&b, first, "i32");

    let tail = ok_unit(&b);
    let body = b.block(vec![array_let, assign_stmt, print_first], Some(tail));
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    let checked = b.finish(Some(main_id), Vec::new());

    let code = gen(&checked);
    let built = must_compile(&code, "assignment-order");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    // Observed Rust order: value first, then the place expression. Ravum §3.3
    // says "évaluation de gauche à droite"; this is finding F3 (low severity:
    // only observable with side effects inside the assignment place).
    assert_eq!(stdout, "val\nidx\n9\n", "observed order (stderr: {stderr})");
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 8. Index and slice bounds: runtime panic with the Rust payload.
// ---------------------------------------------------------------------------

#[test]
fn audit_index_out_of_bounds_panics_at_runtime() {
    if skip("audit_index_out_of_bounds_panics_at_runtime") {
        return;
    }
    let b = B::new();
    let main_id = b.id();

    // let mut v: Vec<i32> = Vec::new(); v.push(1); v.push(2); v.push(3);
    let new_call = b.call_free("Vec::new", Vec::new(), "Vec::new");
    let element = i32_ty(&b);
    let vec_path = b.generic_path("Vec", vec![element]);
    let vec_ty = b.ty(TypeKind::Path(vec_path), Some(STy::Vec(Box::new(STy::I32))));
    let v_let = b.let_stmt_mut("v", Some(vec_ty), new_call);
    let mut statements = vec![v_let];
    for value in [1u128, 2, 3] {
        let receiver = b.var("v", Some(STy::Vec(Box::new(STy::I32))));
        let argument = b.int(value, Some(STy::I32));
        let push = b.method_builtin(receiver, "push", vec![argument], "Vec::push", STy::Unit);
        let push_stmt = b.stmt(push);
        statements.push(push_stmt);
    }

    // let argc: usize = rv_args().len(); let index: usize = argc + 4; (runtime)
    let args_call = b.call_free("args", Vec::new(), "std::env::args");
    let len_call = b.method_builtin(args_call, "len", Vec::new(), "Vec::len", STy::Usize);
    let argc_ty = usize_ty(&b);
    let argc_let = b.let_stmt("argc", Some(argc_ty), len_call);
    statements.push(argc_let);
    let argc_value = b.var("argc", Some(STy::Usize));
    let four = b.int(4, Some(STy::Usize));
    let index_expr = b.e(
        ExprKind::Binary {
            op: BinOp::Add,
            lhs: Box::new(argc_value),
            rhs: Box::new(four),
        },
        Some(STy::Usize),
    );
    let index_ty = usize_ty(&b);
    let index_let = b.let_stmt("index", Some(index_ty), index_expr);
    statements.push(index_let);

    let indexed = {
        let base = b.var("v", Some(STy::Vec(Box::new(STy::I32))));
        let index = b.var("index", Some(STy::Usize));
        b.e(
            ExprKind::Index {
                base: Box::new(base),
                index: Box::new(index),
            },
            Some(STy::I32),
        )
    };
    let print_indexed = println_value(&b, indexed, "i32");
    statements.push(print_indexed);

    let tail = ok_unit(&b);
    let body = b.block(statements, Some(tail));
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    let checked = b.finish(Some(main_id), Vec::new());
    let code = gen(&checked);
    let built = must_compile(&code, "index-oob");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "");
    assert!(
        stderr.starts_with("panic: index out of bounds"),
        "unexpected payload: {stderr}"
    );
    assert_eq!(status, 1, "OOB index must exit with code 1");
}

#[test]
fn audit_slice_range_out_of_bounds_panics_at_runtime() {
    if skip("audit_slice_range_out_of_bounds_panics_at_runtime") {
        return;
    }
    let b = B::new();
    let main_id = b.id();

    // fn take_first(xs: &[i32]) -> i32 { xs[0] }
    let take_id = b.id();
    let slice_inner = b.named_ty("i32", Some(STy::I32));
    let slice_ty = b.ty(
        TypeKind::Slice(Box::new(slice_inner)),
        Some(STy::Slice(Box::new(STy::I32))),
    );
    let param_ty = b.ty(
        TypeKind::Ref {
            mutable: false,
            inner: Box::new(slice_ty),
        },
        Some(STy::Ref {
            mutable: false,
            inner: Box::new(STy::Slice(Box::new(STy::I32))),
        }),
    );
    let param = make_param(&b, "xs", param_ty);
    let first = {
        let base = b.var(
            "xs",
            Some(STy::Ref {
                mutable: false,
                inner: Box::new(STy::Slice(Box::new(STy::I32))),
            }),
        );
        let index = b.int(0, Some(STy::Usize));
        b.e(
            ExprKind::Index {
                base: Box::new(base),
                index: Box::new(index),
            },
            Some(STy::I32),
        )
    };
    let take_body = b.block(Vec::new(), Some(first));
    let take_ret = i32_ty(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        take_id,
        "take_first",
        Vis::Private,
        false,
        vec![param],
        take_ret,
        take_body,
    ));

    // let mut v: Vec<i32> = Vec::new(); v.push(1); v.push(2); v.push(3);
    let new_call = b.call_free("Vec::new", Vec::new(), "Vec::new");
    let element = i32_ty(&b);
    let vec_path = b.generic_path("Vec", vec![element]);
    let vec_ty = b.ty(TypeKind::Path(vec_path), Some(STy::Vec(Box::new(STy::I32))));
    let v_let = b.let_stmt_mut("v", Some(vec_ty), new_call);
    let mut statements = vec![v_let];
    for value in [1u128, 2, 3] {
        let receiver = b.var("v", Some(STy::Vec(Box::new(STy::I32))));
        let argument = b.int(value, Some(STy::I32));
        let push = b.method_builtin(receiver, "push", vec![argument], "Vec::push", STy::Unit);
        let push_stmt = b.stmt(push);
        statements.push(push_stmt);
    }

    // let start: usize = rv_args().len() - 1; let end: usize = start + 9;
    let args_call = b.call_free("args", Vec::new(), "std::env::args");
    let len_call = b.method_builtin(args_call, "len", Vec::new(), "Vec::len", STy::Usize);
    let argc_ty = usize_ty(&b);
    let argc_let = b.let_stmt("argc", Some(argc_ty), len_call);
    statements.push(argc_let);
    let argc_value = b.var("argc", Some(STy::Usize));
    let one = b.int(1, Some(STy::Usize));
    let start_expr = b.e(
        ExprKind::Binary {
            op: BinOp::Sub,
            lhs: Box::new(argc_value),
            rhs: Box::new(one),
        },
        Some(STy::Usize),
    );
    let start_ty = usize_ty(&b);
    let start_let = b.let_stmt("start", Some(start_ty), start_expr);
    statements.push(start_let);
    let start_value = b.var("start", Some(STy::Usize));
    let nine = b.int(9, Some(STy::Usize));
    let end_expr = b.e(
        ExprKind::Binary {
            op: BinOp::Add,
            lhs: Box::new(start_value),
            rhs: Box::new(nine),
        },
        Some(STy::Usize),
    );
    let end_ty = usize_ty(&b);
    let end_let = b.let_stmt("end", Some(end_ty), end_expr);
    statements.push(end_let);

    // take_first(&v[start..end])
    let slice = {
        let base = b.var("v", Some(STy::Vec(Box::new(STy::I32))));
        let start = b.var("start", Some(STy::Usize));
        let end = b.var("end", Some(STy::Usize));
        let range = b.e(
            ExprKind::Range {
                start: Some(Box::new(start)),
                end: Some(Box::new(end)),
                inclusive: false,
            },
            None,
        );
        let indexed = b.e(
            ExprKind::Index {
                base: Box::new(base),
                index: Box::new(range),
            },
            Some(STy::Slice(Box::new(STy::I32))),
        );
        b.e(
            ExprKind::Unary {
                op: UnOp::Ref,
                expr: Box::new(indexed),
            },
            Some(STy::Ref {
                mutable: false,
                inner: Box::new(STy::Slice(Box::new(STy::I32))),
            }),
        )
    };
    let call = b.call_user("take_first", vec![slice], take_id);
    let print_call = println_value(&b, call, "i32");
    statements.push(print_call);

    let tail = ok_unit(&b);
    let body = b.block(statements, Some(tail));
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    let checked = b.finish(Some(main_id), Vec::new());
    let code = gen(&checked);
    let built = must_compile(&code, "slice-oob");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "");
    assert!(
        stderr.starts_with("panic: range end index 9 out of range"),
        "unexpected payload: {stderr}"
    );
    assert_eq!(status, 1, "slice OOB must exit with code 1");
}

// ---------------------------------------------------------------------------
// 9. Casts follow Rust's documented, saturating semantics.
// ---------------------------------------------------------------------------

#[test]
fn audit_casts_are_rust_defined_and_saturating() {
    if skip("audit_casts_are_rust_defined_and_saturating") {
        return;
    }
    let b = B::new();
    let main_id = b.id();
    let mut statements = Vec::new();

    // let a: i32 = 3.9 as i32;  => 3
    let float = b.float("3.9", Some(STy::F64));
    let i32_node = i32_ty(&b);
    let cast_a = b.e(
        ExprKind::Cast {
            expr: Box::new(float),
            ty: i32_node,
        },
        Some(STy::I32),
    );
    let a_ty = i32_ty(&b);
    statements.push(b.let_stmt("a", Some(a_ty), cast_a));
    let a_value = b.var("a", Some(STy::I32));
    statements.push(println_value(&b, a_value, "i32"));

    // let b: u8 = -1.0 as u8;  => 0 (saturating)
    let one_float = b.float("1.0", Some(STy::F64));
    let negative = b.e(
        ExprKind::Unary {
            op: UnOp::Neg,
            expr: Box::new(one_float),
        },
        Some(STy::F64),
    );
    let u8_node = b.named_ty("u8", Some(STy::U8));
    let cast_b = b.e(
        ExprKind::Cast {
            expr: Box::new(negative),
            ty: u8_node,
        },
        Some(STy::U8),
    );
    let b_ty = b.named_ty("u8", Some(STy::U8));
    statements.push(b.let_stmt("b", Some(b_ty), cast_b));
    let b_value = b.var("b", Some(STy::U8));
    statements.push(println_value(&b, b_value, "u8"));

    // let c: u8 = 300.0 as u8;  => 255
    let big_float = b.float("300.0", Some(STy::F64));
    let u8_node = b.named_ty("u8", Some(STy::U8));
    let cast_c = b.e(
        ExprKind::Cast {
            expr: Box::new(big_float),
            ty: u8_node,
        },
        Some(STy::U8),
    );
    let c_ty = b.named_ty("u8", Some(STy::U8));
    statements.push(b.let_stmt("c", Some(c_ty), cast_c));
    let c_value = b.var("c", Some(STy::U8));
    statements.push(println_value(&b, c_value, "u8"));

    // let d: i64 = 1e20 as i64;  => i64::MAX
    let huge = b.float("1e20", Some(STy::F64));
    let i64_node = b.named_ty("i64", Some(STy::I64));
    let cast_d = b.e(
        ExprKind::Cast {
            expr: Box::new(huge),
            ty: i64_node,
        },
        Some(STy::I64),
    );
    let d_ty = b.named_ty("i64", Some(STy::I64));
    statements.push(b.let_stmt("d", Some(d_ty), cast_d));
    let d_value = b.var("d", Some(STy::I64));
    statements.push(println_value(&b, d_value, "i64"));

    // let e: u8 = 300 as u8;  => 44 (truncation)
    let int_literal = b.int(300, Some(STy::I32));
    let u8_node = b.named_ty("u8", Some(STy::U8));
    let cast_e = b.e(
        ExprKind::Cast {
            expr: Box::new(int_literal),
            ty: u8_node,
        },
        Some(STy::U8),
    );
    let e_ty = b.named_ty("u8", Some(STy::U8));
    statements.push(b.let_stmt("e", Some(e_ty), cast_e));
    let e_value = b.var("e", Some(STy::U8));
    statements.push(println_value(&b, e_value, "u8"));

    let tail = ok_unit(&b);
    let body = b.block(statements, Some(tail));
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    let checked = b.finish(Some(main_id), Vec::new());
    let code = gen(&checked);
    let built = must_compile(&code, "casts");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "3\n0\n255\n9223372036854775807\n44\n",
        "saturating/truncating casts (stderr: {stderr})"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 10. Drop: `drop(x)` is immediate; scope drop order is unobservable.
// ---------------------------------------------------------------------------

#[test]
fn audit_drop_is_immediate_and_scope_order_is_unobservable() {
    if skip("audit_drop_is_immediate_and_scope_order_is_unobservable") {
        return;
    }
    let b = B::new();
    let main_id = b.id();

    let from_call = b.call_free("String::from", vec![b.text("payload")], "String::from");
    let string_ty = b.named_ty("String", Some(STy::String));
    let s_let = b.let_stmt("s", Some(string_ty), from_call);
    let before = println_text(&b, "before");
    let drop_call = {
        let owned = b.var("s", Some(STy::String));
        b.call_free("drop", vec![owned], "drop")
    };
    let drop_stmt = b.stmt(drop_call);
    let after = println_text(&b, "after");

    let tail = ok_unit(&b);
    let body = b.block(vec![s_let, before, drop_stmt, after], Some(tail));
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    let checked = b.finish(Some(main_id), Vec::new());
    let code = gen(&checked);
    assert!(code.contains("drop(s);"), "explicit drop mapping:\n{code}");
    let built = must_compile(&code, "drop");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "before\nafter\n",
        "drop must not print (stderr: {stderr})"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 11. Panic payloads and exit codes.
// ---------------------------------------------------------------------------

fn panic_program(kind: PanicKind) -> CheckedProgram {
    let b = B::new();
    let main_id = b.id();
    let statements = match kind {
        PanicKind::Assert => {
            let condition = b.boolean(false);
            let call = b.call_free("assert", vec![condition], "std::panic::assert");
            vec![b.stmt(call)]
        }
        PanicKind::Panic => {
            let message = b.text("boom");
            let call = b.call_free("panic", vec![message], "std::panic::panic");
            vec![b.stmt(call)]
        }
        PanicKind::OptionUnwrap => {
            let path = b.path(&["None"]);
            b.facts.borrow_mut().resolutions.insert(
                path.id,
                Resolution::BuiltinConst {
                    path: "Option::None".to_string(),
                },
            );
            let none = b.e(ExprKind::Path(path), Some(STy::Option(Box::new(STy::I32))));
            let option_ty = {
                let element = i32_ty(&b);
                let option_path = b.generic_path("Option", vec![element]);
                b.ty(
                    TypeKind::Path(option_path),
                    Some(STy::Option(Box::new(STy::I32))),
                )
            };
            let none_let = b.let_stmt("maybe", Some(option_ty), none);
            let receiver = b.var("maybe", Some(STy::Option(Box::new(STy::I32))));
            let unwrap =
                b.method_builtin(receiver, "unwrap", Vec::new(), "Option::unwrap", STy::I32);
            let unwrap_ty = i32_ty(&b);
            let unwrap_let = b.let_stmt("value", Some(unwrap_ty), unwrap);
            vec![none_let, unwrap_let]
        }
        PanicKind::ResultUnwrap => {
            let error_call = b.call_free("Error::new", vec![b.text("x")], "Error::new");
            let result_expr = b.call_prelude("Err", vec![error_call]);
            let result_ty = b.ty(
                TypeKind::Path(b.path(&["Result"])),
                Some(STy::Result(
                    Box::new(STy::I32),
                    Box::new(STy::Nominal {
                        def: 901_001,
                        name: "Error".to_string(),
                        args: Vec::new(),
                    }),
                )),
            );
            let result_let = b.let_stmt("result", Some(result_ty), result_expr);
            let receiver = b.var(
                "result",
                Some(STy::Result(
                    Box::new(STy::I32),
                    Box::new(STy::Nominal {
                        def: 901_001,
                        name: "Error".to_string(),
                        args: Vec::new(),
                    }),
                )),
            );
            let unwrap =
                b.method_builtin(receiver, "unwrap", Vec::new(), "Result::unwrap", STy::I32);
            let unwrap_ty = i32_ty(&b);
            let unwrap_let = b.let_stmt("value", Some(unwrap_ty), unwrap);
            vec![result_let, unwrap_let]
        }
    };
    let tail = ok_unit(&b);
    let body = b.block(statements, Some(tail));
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    b.finish(Some(main_id), Vec::new())
}

#[derive(Clone, Copy)]
enum PanicKind {
    Assert,
    Panic,
    OptionUnwrap,
    ResultUnwrap,
}

#[test]
fn audit_panic_payloads_and_exit_codes() {
    if skip("audit_panic_payloads_and_exit_codes") {
        return;
    }
    let cases = [
        (
            PanicKind::Assert,
            "panic: assertion failed: main.rv:1:1\n",
            "assert",
        ),
        (PanicKind::Panic, "panic: boom\n  --> main.rv:1\n", "panic"),
        (
            PanicKind::OptionUnwrap,
            // STD-11.2 (MUST): the specified text, not Rust's default.
            "panic: called Option::unwrap on None\n  --> main.rv:1\n",
            "option-unwrap",
        ),
        (
            PanicKind::ResultUnwrap,
            // STD-11.2 (MUST): the `Err` content is not formatted.
            "panic: called Result::unwrap on an Err value\n  --> main.rv:1\n",
            "result-unwrap",
        ),
    ];
    for (kind, expected, label) in cases {
        let checked = panic_program(kind);
        let code = gen(&checked);
        let built = must_compile(&code, label);
        let (stdout, stderr, status) = run(&built.binary, &[]);
        assert_eq!(stdout, "", "panic test must not print on stdout ({label})");
        assert_eq!(stderr, expected, "unexpected payload for `{label}`");
        assert_eq!(status, 1, "panic must exit with code 1 (`{label}`)");
    }
}

// ---------------------------------------------------------------------------
// 12. Test runner: text format, summary, exit codes, main not executed.
// ---------------------------------------------------------------------------

fn test_runner_program() -> CheckedProgram {
    let b = B::new();

    // test fn ok_one() { println("ran ok_one"); }  (prints, then succeeds)
    let ok_id = b.id();
    let ok_print = println_text(&b, "ran ok_one");
    let ok_body = b.block(vec![ok_print], None);
    let ok_ret = unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        ok_id,
        "ok_one",
        Vis::Private,
        true,
        Vec::new(),
        ok_ret,
        ok_body,
    ));

    // test fn assert_fails() { assert(false); }
    let assert_id = b.id();
    let condition = b.boolean(false);
    let assert_call = b.call_free("assert", vec![condition], "std::panic::assert");
    let assert_body = b.block(vec![b.stmt(assert_call)], None);
    let assert_ret = unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        assert_id,
        "assert_fails",
        Vis::Private,
        true,
        Vec::new(),
        assert_ret,
        assert_body,
    ));

    // test fn result_fails() -> Result<(), Error> { Err(Error::new("nope")) }
    let result_id = b.id();
    let error_call = b.call_free("Error::new", vec![b.text("nope")], "Error::new");
    let err_expr = b.call_prelude("Err", vec![error_call]);
    let result_body = b.block(Vec::new(), Some(err_expr));
    let result_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        result_id,
        "result_fails",
        Vis::Private,
        true,
        Vec::new(),
        result_ret,
        result_body,
    ));

    // fn main() { println("USER MAIN"); }
    let main_id = b.id();
    let main_print = println_text(&b, "USER MAIN");
    let main_body = b.block(vec![main_print], None);
    let main_ret = unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        main_body,
    ));

    b.finish(Some(main_id), vec![ok_id, assert_id, result_id])
}

#[test]
fn audit_test_runner_format_summary_and_exit_codes() {
    if skip("audit_test_runner_format_summary_and_exit_codes") {
        return;
    }
    let options = GenOptions {
        test_mode: true,
        ..Default::default()
    };
    let code = gen_with(&test_runner_program(), &options);
    let built = must_compile(&code, "runner");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    let expected = concat!(
        "running 3 tests\n",
        "ran ok_one\n",
        "test ok_one ... ok\n",
        "test assert_fails ... FAILED\n",
        "    panicked: assertion failed: main.rv:1:1\n",
        "test result_fails ... FAILED\n",
        "    error: nope\n",
        "\n",
        "test result: FAILED; 1 passed; 2 failed; 0 ignored; 0 filtered out\n",
    );
    assert_eq!(stdout, expected, "runner output (stderr: {stderr})");
    assert_eq!(status, 1, "one failed test must exit with code 1");
    assert!(
        !stdout.contains("USER MAIN"),
        "the user `main` must not run in test mode"
    );
}

#[test]
fn audit_test_runner_all_pass_exits_zero() {
    if skip("audit_test_runner_all_pass_exits_zero") {
        return;
    }
    let b = B::new();
    let first_id = b.id();
    let first_print = println_text(&b, "first");
    let first_body = b.block(vec![first_print], None);
    let first_ret = unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        first_id,
        "first",
        Vis::Private,
        true,
        Vec::new(),
        first_ret,
        first_body,
    ));
    let second_id = b.id();
    let second_print = println_text(&b, "second");
    let second_body = b.block(vec![second_print], None);
    let second_ret = unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        second_id,
        "second",
        Vis::Private,
        true,
        Vec::new(),
        second_ret,
        second_body,
    ));
    let checked = b.finish(None, vec![first_id, second_id]);

    let options = GenOptions {
        test_mode: true,
        ..Default::default()
    };
    let code = gen_with(&checked, &options);
    let built = must_compile(&code, "runner-pass");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout,
        "running 2 tests\nfirst\ntest first ... ok\nsecond\ntest second ... ok\n\n\
         test result: ok; 2 passed; 0 failed; 0 ignored; 0 filtered out\n",
        "runner output (stderr: {stderr})"
    );
    assert_eq!(status, 0, "all tests passing must exit with code 0");
}

// ---------------------------------------------------------------------------
// 13. F4: `exit()` inside a test bypasses the runner (no summary, silent
//     truncation of the remaining tests).
// ---------------------------------------------------------------------------

#[test]
fn audit_exit_inside_a_test_bypasses_the_runner() {
    if skip("audit_exit_inside_a_test_bypasses_the_runner") {
        return;
    }
    let b = B::new();
    // test fn quits() { exit(0); }
    let quit_id = b.id();
    let zero = b.int(0, Some(STy::I32));
    let exit_call = b.call_free("exit", vec![zero], "std::process::exit");
    let quit_body = b.block(vec![b.stmt(exit_call)], None);
    let quit_ret = unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        quit_id,
        "quits",
        Vis::Private,
        true,
        Vec::new(),
        quit_ret,
        quit_body,
    ));
    // test fn after() { println("after ran"); }
    let after_id = b.id();
    let after_print = println_text(&b, "after ran");
    let after_body = b.block(vec![after_print], None);
    let after_ret = unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        after_id,
        "after",
        Vis::Private,
        true,
        Vec::new(),
        after_ret,
        after_body,
    ));
    let checked = b.finish(None, vec![quit_id, after_id]);

    let options = GenOptions {
        test_mode: true,
        ..Default::default()
    };
    let code = gen_with(&checked, &options);
    let built = must_compile(&code, "runner-exit");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    // Observed: the `running N tests` header is printed before the first test, then
    // the process exits from inside the test, before any result line or summary;
    // the following test never runs.
    assert_eq!(stdout, "running 2 tests\n", "runner output: {stdout}");
    assert_eq!(status, 0, "the test's exit code wins (stderr: {stderr})");
    assert!(!stdout.contains("passed;"), "no summary is printed");
    assert!(
        !stdout.contains("test result:"),
        "no summary line is printed"
    );
}

// ---------------------------------------------------------------------------
// 14. String and char escaping round-trips byte for byte.
// ---------------------------------------------------------------------------

#[test]
fn audit_string_and_char_escaping_round_trips() {
    if skip("audit_string_and_char_escaping_round_trips") {
        return;
    }
    let b = B::new();
    let main_id = b.id();

    let payload = "A\"B\\C\nD\tE\0F\u{1}G é 😀";
    let from_call = b.call_free("String::from", vec![b.text(payload)], "String::from");
    let string_ty = b.named_ty("String", Some(STy::String));
    let payload_let = b.let_stmt("s", Some(string_ty), from_call);
    let payload_value = b.var("s", Some(STy::String));
    let print_payload = println_expr(&b, payload_value);
    let print_payload_stmt = b.stmt(print_payload);

    let quote_char = b.chr('\'');
    let char_ty = b.named_ty("char", Some(STy::Char));
    let char_let = b.let_stmt("c", Some(char_ty), quote_char);
    let char_value = b.var("c", Some(STy::Char));
    let print_char = println_value(&b, char_value, "char");

    let tail = ok_unit(&b);
    let body = b.block(
        vec![payload_let, print_payload_stmt, char_let, print_char],
        Some(tail),
    );
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    let checked = b.finish(Some(main_id), Vec::new());
    let code = gen(&checked);
    let built = must_compile(&code, "escaping");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    let expected = format!("{payload}\n'\n");
    assert_eq!(
        stdout.as_bytes(),
        expected.as_bytes(),
        "byte-exact escaping (stderr: {stderr})"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 15. Coercions at call sites: `&String -> &str`, `&[T; N] -> &[T]`.
// ---------------------------------------------------------------------------

#[test]
fn audit_coercions_apply_at_call_sites() {
    if skip("audit_coercions_apply_at_call_sites") {
        return;
    }
    let b = B::new();
    let main_id = b.id();

    // fn text_len(s: &str) -> usize { s.len() }
    let text_len_id = b.id();
    let str_ty = b.named_ty("str", Some(STy::Str));
    let text_param_ty = b.ty(
        TypeKind::Ref {
            mutable: false,
            inner: Box::new(str_ty),
        },
        Some(STy::Ref {
            mutable: false,
            inner: Box::new(STy::Str),
        }),
    );
    let text_param = make_param(&b, "s", text_param_ty);
    let text_value = b.var(
        "s",
        Some(STy::Ref {
            mutable: false,
            inner: Box::new(STy::Str),
        }),
    );
    let len = b.method_builtin(text_value, "len", Vec::new(), "str::len", STy::Usize);
    let text_len_body = b.block(Vec::new(), Some(len));
    let text_len_ret = usize_ty(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        text_len_id,
        "text_len",
        Vis::Private,
        false,
        vec![text_param],
        text_len_ret,
        text_len_body,
    ));

    // fn slice_first(xs: &[i32]) -> i32 { xs[0] }
    let slice_first_id = b.id();
    let element = b.named_ty("i32", Some(STy::I32));
    let slice_ty = b.ty(
        TypeKind::Slice(Box::new(element)),
        Some(STy::Slice(Box::new(STy::I32))),
    );
    let slice_param_ty = b.ty(
        TypeKind::Ref {
            mutable: false,
            inner: Box::new(slice_ty),
        },
        Some(STy::Ref {
            mutable: false,
            inner: Box::new(STy::Slice(Box::new(STy::I32))),
        }),
    );
    let slice_param = make_param(&b, "xs", slice_param_ty);
    let first = {
        let base = b.var(
            "xs",
            Some(STy::Ref {
                mutable: false,
                inner: Box::new(STy::Slice(Box::new(STy::I32))),
            }),
        );
        let index = b.int(0, Some(STy::Usize));
        b.e(
            ExprKind::Index {
                base: Box::new(base),
                index: Box::new(index),
            },
            Some(STy::I32),
        )
    };
    let slice_first_body = b.block(Vec::new(), Some(first));
    let slice_first_ret = i32_ty(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        slice_first_id,
        "slice_first",
        Vis::Private,
        false,
        vec![slice_param],
        slice_first_ret,
        slice_first_body,
    ));

    // let s: String = String::from("abc");
    let from_call = b.call_free("String::from", vec![b.text("abc")], "String::from");
    let string_ty = b.named_ty("String", Some(STy::String));
    let string_let = b.let_stmt("s", Some(string_ty), from_call);

    // let n: usize = text_len(&s);
    let borrow_string = {
        let value = b.var("s", Some(STy::String));
        b.e(
            ExprKind::Unary {
                op: UnOp::Ref,
                expr: Box::new(value),
            },
            Some(STy::Ref {
                mutable: false,
                inner: Box::new(STy::String),
            }),
        )
    };
    let text_len_call = b.call_user("text_len", vec![borrow_string], text_len_id);
    let n_ty = usize_ty(&b);
    let n_let = b.let_stmt("n", Some(n_ty), text_len_call);
    let n_value = b.var("n", Some(STy::Usize));
    let print_n = println_value(&b, n_value, "usize");

    // let arr: [i32; 2] = [4, 5];
    let array_element = i32_ty(&b);
    let array_len = b.int(2, Some(STy::Usize));
    let array_ty = b.ty(
        TypeKind::Array {
            elem: Box::new(array_element),
            len: Box::new(array_len),
        },
        Some(STy::Array {
            elem: Box::new(STy::I32),
            len: 2,
        }),
    );
    let four = b.int(4, Some(STy::I32));
    let five = b.int(5, Some(STy::I32));
    let array = b.e(
        ExprKind::Array(vec![four, five]),
        Some(STy::Array {
            elem: Box::new(STy::I32),
            len: 2,
        }),
    );
    let array_let = b.let_stmt("arr", Some(array_ty), array);

    // let m: i32 = slice_first(&arr);
    let borrow_array = {
        let value = b.var(
            "arr",
            Some(STy::Array {
                elem: Box::new(STy::I32),
                len: 2,
            }),
        );
        b.e(
            ExprKind::Unary {
                op: UnOp::Ref,
                expr: Box::new(value),
            },
            Some(STy::Ref {
                mutable: false,
                inner: Box::new(STy::Array {
                    elem: Box::new(STy::I32),
                    len: 2,
                }),
            }),
        )
    };
    let slice_call = b.call_user("slice_first", vec![borrow_array], slice_first_id);
    let m_ty = i32_ty(&b);
    let m_let = b.let_stmt("m", Some(m_ty), slice_call);
    let m_value = b.var("m", Some(STy::I32));
    let print_m = println_value(&b, m_value, "i32");

    let tail = ok_unit(&b);
    let body = b.block(
        vec![string_let, n_let, print_n, array_let, m_let, print_m],
        Some(tail),
    );
    let main_ret = result_unit_ret(&b);
    b.items.borrow_mut().push(make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    ));
    let checked = b.finish(Some(main_id), Vec::new());
    let code = gen(&checked);
    let built = must_compile(&code, "coercions");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "3\n4\n", "call-site coercions (stderr: {stderr})");
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 16. F0: `#![forbid(unsafe_code)]` is conditional. FFI programs (`extern "C"`)
//     relax it to `#![allow(unsafe_code)]` and the generator emits one `unsafe`
//     block per extern wrapper. This is the only place where generated code is
//     not safe-by-construction, so it is audited explicitly.
// ---------------------------------------------------------------------------

struct ExternProgram {
    checked: CheckedProgram,
    extern_id: NodeId,
}

fn extern_program(use_text_parameter: bool) -> ExternProgram {
    let b = B::new();
    let extern_id = b.id();
    let params;
    let ret;
    let symbol;
    let callee_name;
    if use_text_parameter {
        let str_ty = b.named_ty("str", Some(STy::Str));
        let text_ty = b.ty(
            TypeKind::Ref {
                mutable: false,
                inner: Box::new(str_ty),
            },
            Some(STy::Ref {
                mutable: false,
                inner: Box::new(STy::Str),
            }),
        );
        params = vec![make_param(&b, "text", text_ty)];
        let ret_inner = b.named_ty("str", Some(STy::Str));
        ret = b.ty(
            TypeKind::Ref {
                mutable: false,
                inner: Box::new(ret_inner),
            },
            Some(STy::Ref {
                mutable: false,
                inner: Box::new(STy::Str),
            }),
        );
        symbol = "getenv";
        callee_name = "getenv";
    } else {
        let value_ty = i32_ty(&b);
        params = vec![make_param(&b, "value", value_ty)];
        ret = i32_ty(&b);
        symbol = "abs";
        callee_name = "abs";
    }
    let fn_name = b.ident(callee_name);
    let extern_fn = ExternFn {
        id: extern_id,
        name: fn_name,
        params,
        ret,
        span: span(),
    };
    let abi = b.ident("C");
    let extern_item = Item {
        id: b.id(),
        vis: Vis::Public(span()),
        kind: ItemKind::Extern(ExternBlock {
            abi,
            lib: None,
            fns: vec![extern_fn],
            span: span(),
        }),
        span: span(),
    };
    b.items.borrow_mut().push(extern_item);
    b.facts
        .borrow_mut()
        .extern_symbols
        .insert(extern_id, symbol.to_string());
    b.facts
        .borrow_mut()
        .item_paths
        .insert(extern_id, format!("crate::rvm_ffi_wrap_{extern_id}"));

    let main_id = b.id();
    let body = if use_text_parameter {
        // No call: the declaration alone is audited; calling an ABI-mismatched
        // signature would be undefined behaviour, so the test never runs it.
        let print = println_text(&b, "declared");
        b.block(vec![print], None)
    } else {
        let negative = b.e(
            ExprKind::Unary {
                op: UnOp::Neg,
                expr: Box::new(b.int(9, Some(STy::I32))),
            },
            Some(STy::I32),
        );
        let call = b.call_user(callee_name, vec![negative], extern_id);
        let print = println_value(&b, call, "i32");
        b.block(vec![print], None)
    };
    let main_ret = unit_ret(&b);
    let main_item = make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    );
    b.items.borrow_mut().push(main_item);
    ExternProgram {
        checked: b.finish(Some(main_id), Vec::new()),
        extern_id,
    }
}

#[test]
fn audit_ffi_relaxes_forbid_unsafe_and_calls_a_real_c_symbol() {
    if skip("audit_ffi_relaxes_forbid_unsafe_and_calls_a_real_c_symbol") {
        return;
    }
    let program = extern_program(false);
    let code = gen(&program.checked);
    assert!(
        code.contains("#![deny(unsafe_code)]"),
        "FFI programs keep a crate-level `deny(unsafe_code)`:\n{code}"
    );
    assert!(
        !code.contains("#![allow(unsafe_code)]"),
        "the crate-level `allow` was replaced by a local one:\n{code}"
    );
    assert!(
        code.contains("#[allow(unsafe_code)]"),
        "each generated wrapper carries the only local `allow`:\n{code}"
    );
    assert!(code.contains("extern \"C\" {"));
    assert!(code.contains("#[link_name = \"abs\"]"));
    assert!(
        code.contains("unsafe { rvm_ffi_"),
        "the generated wrapper is the only unsafe block:\n{code}"
    );
    // Exactly one unsafe block for one extern function.
    assert_eq!(
        code.matches("unsafe {").count(),
        1,
        "one extern declaration => one generated unsafe block"
    );
    let built = must_compile(&code, "ffi-abs-audit");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "9\n", "stderr: {stderr}\n--- generated ---\n{code}");
    assert_eq!(status, 0, "stderr: {stderr}");
    let _ = program.extern_id;
}

#[test]
fn audit_ffi_rejects_non_ffi_safe_types() {
    let program = extern_program(true);
    let error = gen_err(&program.checked);
    assert!(
        error.message.contains("non-FFI-safe"),
        "the backend must reject ABI-unsafe extern signatures, got: {}",
        error.message
    );
}

/// Resolved type of the scalar names this audit needs at the FFI boundary.
fn scalar_type(b: &B, name: &str) -> (AstType, STy) {
    let resolved = match name {
        "i32" => STy::I32,
        "i128" => STy::I128,
        "u128" => STy::U128,
        other => panic!("scalar_type: unhandled type `{other}`"),
    };
    (b.named_ty(name, Some(resolved.clone())), resolved)
}

/// A hand-built program with one `extern "C"` declaration, driven straight into
/// the backend (no checker in between). `main` never calls the symbol: only the
/// declaration is audited, so no ABI mismatch is ever executed.
fn extern_program_with_types(param: Option<&str>, ret: &str) -> CheckedProgram {
    let b = B::new();
    let extern_id = b.id();
    let params = match param {
        Some(name) => {
            let (ty, _) = scalar_type(&b, name);
            vec![make_param(&b, "value", ty)]
        }
        None => Vec::new(),
    };
    let (ret_ty, _) = scalar_type(&b, ret);
    let extern_fn = ExternFn {
        id: extern_id,
        name: b.ident("foreign"),
        params,
        ret: ret_ty,
        span: span(),
    };
    b.items.borrow_mut().push(Item {
        id: b.id(),
        vis: Vis::Public(span()),
        kind: ItemKind::Extern(ExternBlock {
            abi: b.ident("C"),
            lib: None,
            fns: vec![extern_fn],
            span: span(),
        }),
        span: span(),
    });
    b.facts
        .borrow_mut()
        .extern_symbols
        .insert(extern_id, "foreign".to_string());

    let main_id = b.id();
    let body = b.block(vec![println_text(&b, "declared")], None);
    let main_ret = unit_ret(&b);
    let main_item = make_fn(
        &b,
        main_id,
        "main",
        Vis::Private,
        false,
        Vec::new(),
        main_ret,
        body,
    );
    b.items.borrow_mut().push(main_item);
    b.finish(Some(main_id), Vec::new())
}

/// C-FFI-1 (S4, 2026-11-14): the backend's admitted-type list is **closed** and
/// identical to the checker's. `i128`/`u128` are withdrawn (C-FFI-2): the checker
/// refuses them before the backend, and this test is the defence-in-depth proof
/// for the backend's own twin list, on a `CheckedProgram` built by hand (no
/// checker run, so only `ast_ffi_safe` can refuse).
#[test]
fn c_ffi_1_backend_refuses_i128_and_u128_in_a_hand_built_program() {
    for (label, param, ret) in [
        ("i128 parameter", Some("i128"), "i32"),
        ("u128 return", None, "u128"),
    ] {
        let checked = extern_program_with_types(param, ret);
        let error = gen_err(&checked);
        assert!(
            error.message.contains("non-FFI-safe"),
            "{label}: the backend must refuse the ABI-unsafe signature, got: {}",
            error.message
        );
    }

    // Control: the very same hand-built shape with admitted types still
    // generates, so the refusal above is about the withdrawn types and not the
    // fixture.
    let checked = extern_program_with_types(Some("i32"), "i32");
    let code = gen(&checked);
    assert!(
        code.contains("extern \"C\" {"),
        "admitted scalar types must still reach the ABI:\n{code}"
    );
}

// ---------------------------------------------------------------------------
// 16 bis. Trust-base guards (design §1 and §3.7 bis, FFI-6).
//
// The memory-safety net of the B path is `rustc` under `forbid(unsafe_code)`:
// a program without `extern` must keep the crate-level `forbid`, even when the
// Ravum source uses an `unsafe { ... }` block (it lowers to a plain Rust block).
// A program with `extern` relaxes it to `deny` and must contain exactly one
// generated `unsafe` construct per wrapper, never one outside those wrappers.
// ---------------------------------------------------------------------------

/// Lines that contain a real `unsafe` construct (`unsafe {` or `unsafe fn`)
/// outside a generated `rvm_ffi_wrap_*` function body. Attribute lines such as
/// `#![deny(unsafe_code)]` / `#[allow(unsafe_code)]` are not constructs.
fn unsafe_constructs_outside_generated_wrappers(code: &str) -> Vec<String> {
    let mut in_wrapper = false;
    let mut depth: i32 = 0;
    let mut offenders = Vec::new();
    for line in code.lines() {
        if line.contains("fn rvm_ffi_wrap_") {
            in_wrapper = true;
        }
        let is_construct = line.contains("unsafe {") || line.contains("unsafe fn");
        if is_construct && !in_wrapper {
            offenders.push(line.trim().to_string());
        }
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        if in_wrapper && depth <= 0 {
            in_wrapper = false;
            depth = 0;
        }
    }
    offenders
}

#[test]
fn audit_no_unsafe_construct_outside_the_generated_ffi_wrapper() {
    if skip("audit_no_unsafe_construct_outside_the_generated_ffi_wrapper") {
        return;
    }
    let code = generate_source(
        "ffi-wrapper-guard",
        r#"use std::io;
extern "C" {
    fn abs(x: i32) -> i32;
}
fn apply(x: i32) -> i32 {
    let first = unsafe { abs(x) };
    let second = unsafe { abs(first) };
    return second;
}
fn main() {
    let n = apply(-9);
    io::println(&n.to_string());
}
"#,
    );
    assert!(
        code.contains("#![deny(unsafe_code)]"),
        "an FFI program keeps the crate-level deny:\n{code}"
    );
    assert!(
        !code.contains("#![allow(unsafe_code)]"),
        "the allow must stay local to the wrapper:\n{code}"
    );
    let wrappers = code.matches("fn rvm_ffi_wrap_").count();
    assert_eq!(wrappers, 1, "one extern function => one wrapper:\n{code}");
    assert_eq!(
        code.matches("unsafe {").count(),
        wrappers,
        "one wrapper => one unsafe construct, no more:\n{code}"
    );
    let offenders = unsafe_constructs_outside_generated_wrappers(&code);
    assert!(
        offenders.is_empty(),
        "unsafe construct(s) outside the generated wrapper: {offenders:?}\n{code}"
    );
    let built = must_compile(&code, "ffi-wrapper-guard");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "9\n", "stderr: {stderr}\n--- generated ---\n{code}");
    assert_eq!(status, 0, "stderr: {stderr}");
}

#[test]
fn audit_unsafe_block_without_extern_keeps_forbid_and_emits_no_unsafe() {
    if skip("audit_unsafe_block_without_extern_keeps_forbid_and_emits_no_unsafe") {
        return;
    }
    let code = generate_source(
        "unsafe-no-extern",
        r#"use std::io;
fn main() {
    let n = unsafe { 40 + 2 };
    io::println(&n.to_string());
}
"#,
    );
    assert!(
        code.contains("#![forbid(unsafe_code)]"),
        "a program without `extern` must keep `#![forbid(unsafe_code)]`:\n{code}"
    );
    assert!(
        !code.contains("#![deny(unsafe_code)]"),
        "forbid must not be relaxed without `extern`:\n{code}"
    );
    assert_eq!(
        code.matches("unsafe {").count(),
        0,
        "a Ravum `unsafe` block without FFI lowers to a plain Rust block:\n{code}"
    );
    let built = must_compile(&code, "unsafe-no-extern");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "42\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 16. P0-A divergences: `&str` positions, `mut` parameters, array-element moves.
//     Each test drives the *real* frontend (loader + checker) so the input is a
//     program `ravum-lang check` accepts, then compiles the emitted Rust and runs
//     it. Contract references: OWN-6.1/6.2 (static text is the only storable
//     reference), TYP-13.1/STD-9.3 (`as_str` views are instruction-scoped),
//     OWN-5.4 (tuple/array element moves), EXP-… (`mut` bindings).
// ---------------------------------------------------------------------------

/// OWN-6.2: a stored/returned `&str` must be `&'static str`; TYP-13.1/STD-9.3: a
/// parameter keeps the elided lifetime so `String::as_str()` views are accepted.
/// A blanket `'static` fix would build the first three positions and break
/// `length(owned.as_str())`; a blanket elision would leave E0106.
#[test]
fn audit_static_str_positions_are_emitted_per_position() {
    if skip("audit_static_str_positions_are_emitted_per_position") {
        return;
    }
    let code = generate_source(
        "p0a-static-str",
        r#"use std::io;
struct S {
    text: &str,
}

fn lit() -> &str {
    return "a";
}

fn stored() -> &str {
    let text = "ravum";
    return text;
}

fn length(s: &str) -> usize {
    return s.len();
}

fn main() {
    let l = "littéral";
    let s = S { text: l };
    let owned = String::from("abc");
    let n = length(owned.as_str());
    io::println(s.text);
    io::println(n.to_string().as_str());
}
"#,
    );
    assert!(
        code.contains("text: &'static str"),
        "a stored `&str` field is `&'static str` (OWN-6.2):\n{code}"
    );
    assert!(
        code.contains("fn lit() -> &'static str"),
        "a returned `&str` is `&'static str` (OWN-6.2):\n{code}"
    );
    assert!(
        code.contains("fn stored() -> &'static str"),
        "a returned `&str` is `&'static str` (OWN-6.2):\n{code}"
    );
    assert!(
        code.contains("fn length(s: &str) -> usize"),
        "a `&str` parameter keeps the elided lifetime (STD-9.3):\n{code}"
    );
    assert!(
        !code.contains("s: &'static str"),
        "a parameter must not be frozen to `'static`:\n{code}"
    );
    let built = must_compile(&code, "p0a-static-str");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "littéral\n3\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// A `mut` parameter binding is part of the checked program; the emitted Rust
/// parameter must carry `mut` or an accepted assignment is E0384 at build time.
#[test]
fn audit_mut_parameter_binding_is_emitted() {
    if skip("audit_mut_parameter_binding_is_emitted") {
        return;
    }
    let code = generate_source(
        "p0a-mut-param",
        r#"use std::io;
fn bump(mut x: i32) -> i32 {
    x = x + 1;
    return x;
}

fn main() {
    let n = bump(1);
    io::println(n.to_string().as_str());
}
"#,
    );
    assert!(
        code.contains("fn bump(mut x: i32) -> i32"),
        "a mutable parameter binding is emitted with `mut`:\n{code}"
    );
    let built = must_compile(&code, "p0a-mut-param");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "2\n", "stderr: {stderr}\n--- generated ---\n{code}");
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// OWN-5.4: moving an array element is legal when the aggregate is not reused.
/// Rust cannot express `a[1]` as a move (E0508), so the backend moves the element
/// with a pattern that binds nothing else.
#[test]
fn audit_array_element_move_builds_and_runs() {
    if skip("audit_array_element_move_builds_and_runs") {
        return;
    }
    let code = generate_source(
        "p0a-array-move",
        r#"use std::io;
fn second(a: [String; 2]) -> String {
    return a[1];
}

fn main() {
    let a = [String::from("left"), String::from("right")];
    io::println(second(a).as_str());
}
"#,
    );
    assert!(
        code.contains("let [_, __rv_el_"),
        "the array element move is lowered to a pattern at the access:\n{code}"
    );
    assert!(
        !code.contains("mut __rv_el_"),
        "no other element is bound, so none can go stale:\n{code}"
    );
    let built = must_compile(&code, "p0a-array-move");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "right\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// The full-rewrite lowering (destructure at the first move, element bindings for
/// every later constant access) must cover the shapes that used to be E0508:
/// several moves of one array, moves with projections, a move followed by a read
/// of another element, and a move into a builtin method argument.
#[test]
fn audit_multiple_array_element_moves_build_and_run() {
    if skip("audit_multiple_array_element_moves_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-array-multiple",
        r#"use std::io;
fn pair(a: [String; 2]) -> (String, String) {
    let x = a[0];
    let y = a[1];
    return (x, y);
}

fn projections(a: [(String, i32); 2]) -> (String, String) {
    let x = a[0].0;
    let y = a[1].0;
    return (x, y);
}

fn read_after(a: [String; 2]) -> usize {
    let x = a[0];
    return a[1].len() + x.len();
}

fn push_two(a: [String; 2]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    v.push(a[0]);
    v.push(a[1]);
    return v;
}

fn copied(a: [(String, i32); 2]) -> i32 {
    return a[0].1;
}

fn main() {
    let a = [String::from("left"), String::from("right")];
    let t = pair(a);
    io::println(t.0.as_str());
    io::println(t.1.as_str());

    let b = [(String::from("L"), 1), (String::from("R"), 2)];
    let u = projections(b);
    io::println(u.0.as_str());
    io::println(u.1.as_str());

    let c = [String::from("aa"), String::from("bbb")];
    io::println(read_after(c).to_string().as_str());

    let d = [String::from("zero"), String::from("one")];
    let v = push_two(d);
    io::println(v.len().to_string().as_str());

    let e = [(String::from("x"), 41), (String::from("y"), 2)];
    io::println(copied(e).to_string().as_str());
}
"#,
    );
    assert!(
        code.contains("return a[0usize].1;"),
        "the Copy projection stays a plain read:\n{code}"
    );
    assert!(
        code.matches("= a; __rv_el_").count() >= 8,
        "every element access of a partially-moved array has its own pattern:\n{code}"
    );
    assert!(
        code.contains("ref __rv_el_"),
        "reading another element of a partially-moved array borrows that element only:\n{code}"
    );
    let built = must_compile(&code, "p0a-array-multiple");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "left\nright\nL\nR\n5\n2\n41\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// The per-access lowering must also reach elements whose array is not a local
/// binding (a struct field, a tuple field, an element of a nested array, `self`),
/// and a re-initialised element whose mobile field was moved. Probe of
/// 2026-11-15 (`T2-FINDINGS.md` §29.4) made durable.
#[test]
fn audit_array_element_paths_under_aggregates_build_and_run() {
    if skip("audit_array_element_paths_under_aggregates_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-array-aggregate-paths",
        r#"use std::io;
struct Basket { items: [String; 2] }
fn basket(x: &str, y: &str) -> Basket {
    return Basket { items: [String::from(x), String::from(y)] };
}

fn field_reinit() {
    let mut b = basket("a", "b");
    let s: String = b.items[0];
    b.items[0] = String::from("x");
    io::println(s.as_str());
    io::println(b.items[0].as_str());
    io::println(b.items[1].as_str());
}

fn tuple_reinit() {
    let mut t: ([String; 2], i32) = ([String::from("a"), String::from("b")], 1);
    let s: String = t.0[0];
    t.0[0] = String::from("x");
    io::println(s.as_str());
    io::println(t.0[0].as_str());
    io::println(t.0[1].as_str());
}

fn nested_reinit() {
    let mut a: [[String; 2]; 2] = [
        [String::from("a"), String::from("b")],
        [String::from("c"), String::from("d")],
    ];
    let s: String = a[0][0];
    a[0][0] = String::from("x");
    io::println(s.as_str());
    io::println(a[0][1].as_str());
    io::println(a[1][1].as_str());
}

struct Card { title: String, n: i32 }
fn card(title: &str, n: i32) -> Card {
    return Card { title: String::from(title), n: n };
}

fn element_field_reinit() {
    let mut a: [Card; 2] = [card("a", 1), card("b", 2)];
    let t: String = a[0].title;
    a[0].title = String::from("x");
    io::println(t.as_str());
    io::println(a[0].title.as_str());
    io::println(a[1].title.as_str());
}

struct Holder { items: [String; 2] }
impl Holder {
    fn first(self) -> String {
        return self.items[0];
    }
}

fn self_move() {
    let h = basket("zero", "one");
    let h = Holder { items: h.items };
    io::println(h.first().as_str());
}

enum Bag { Items([String; 2]), Empty }
fn from_bag(b: Bag) -> String {
    match b {
        Bag::Items(a) => {
            let s: String = a[0];
            return s;
        }
        Bag::Empty => {
            return String::from("none");
        }
    }
}

fn match_move() {
    let b = Bag::Items([String::from("zero"), String::from("one")]);
    io::println(from_bag(b).as_str());
}

fn block_tail() -> String {
    let mut a = [String::from("a"), String::from("b")];
    let s: String = a[0];
    a[0] = String::from("x");
    s
}

fn main() {
    field_reinit();
    tuple_reinit();
    nested_reinit();
    element_field_reinit();
    self_move();
    match_move();
    io::println(block_tail().as_str());
}
"#,
    );
    let built = must_compile(&code, "p0a-array-aggregate-paths");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "a\nx\nb\na\nx\nb\na\nb\nd\na\nx\nb\nzero\nzero\na\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// A projection after the index: `a[1].0` moves the element's mobile field
/// (OWN-5.3), `a[0].1` only copies a `Copy` field and must stay a plain read.
#[test]
fn audit_array_element_projection_moves_only_mobile_fields() {
    if skip("audit_array_element_projection_moves_only_mobile_fields") {
        return;
    }
    let code = generate_source(
        "p0a-array-projection",
        r#"use std::io;
fn moved(a: [(String, i32); 2]) -> String {
    return a[1].0;
}

fn copied(a: [(String, i32); 2]) -> i32 {
    return a[0].1;
}

fn main() {
    let a = [(String::from("l"), 41), (String::from("r"), 2)];
    let b = [(String::from("l"), 41), (String::from("r"), 2)];
    io::println(moved(a).as_str());
    io::println(copied(b).to_string().as_str());
}
"#,
    );
    assert!(
        code.contains("return a[0usize].1;"),
        "a Copy projection stays a plain indexed read:\n{code}"
    );
    let built = must_compile(&code, "p0a-array-projection");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "r\n41\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// A dynamic index move consumes the array through `into_iter`; an out-of-range
/// index must panic with rustc's own array-index text (measured on rustc 1.95).
#[test]
fn audit_dynamic_array_element_move_keeps_bounds_panic() {
    if skip("audit_dynamic_array_element_move_keeps_bounds_panic") {
        return;
    }
    let code = generate_source(
        "p0a-array-dynamic",
        r#"use std::io;
fn pick(a: [String; 2], i: usize) -> String {
    return a[i];
}

fn main() {
    let a = [String::from("zero"), String::from("one")];
    io::println(pick(a, 1).as_str());
}
"#,
    );
    assert!(
        code.contains(".into_iter().nth("),
        "a dynamic element move consumes the array:\n{code}"
    );
    let built = must_compile(&code, "p0a-array-dynamic");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "one\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");

    let out_of_bounds = generate_source(
        "p0a-array-dynamic-oob",
        r#"use std::io;
fn pick(a: [String; 2], i: usize) -> String {
    return a[i];
}

fn main() {
    let a = [String::from("zero"), String::from("one")];
    let s = pick(a, 2);
    io::println(s.as_str());
}
"#,
    );
    let built = must_compile(&out_of_bounds, "p0a-array-dynamic-oob");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "", "the panic stops the program: {stdout}");
    assert_eq!(
        status, 1,
        "a bounds panic exits non-zero (stderr: {stderr})"
    );
    assert!(
        stderr.contains("index out of bounds: the len is 2 but the index is 2"),
        "the bounds panic keeps rustc's message: {stderr}"
    );
}

/// `ravum-lang test --filter X` forwards `--filter X`; the emitted runner must
/// honour it and print the rustc-compatible summary line.
#[test]
fn audit_test_runner_filter_and_summary_line() {
    if skip("audit_test_runner_filter_and_summary_line") {
        return;
    }
    let options = GenOptions {
        test_mode: true,
        ..Default::default()
    };
    let code = generate_source_with(
        "p0a-runner-filter",
        r#"test fn alpha_works() {
    assert(true);
}

test fn beta_works() {
    assert(true);
}

fn main() {
}
"#,
        &options,
    );
    let built = must_compile(&code, "p0a-runner-filter");
    let (all, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        all,
        "running 2 tests\ntest alpha_works ... ok\ntest beta_works ... ok\n\n\
              test result: ok; 2 passed; 0 failed; 0 ignored; 0 filtered out\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0);
    let (filtered, stderr, status) = run(&built.binary, &["--filter", "beta"]);
    assert_eq!(
        filtered,
        "running 1 tests\ntest beta_works ... ok\n\n\
                   test result: ok; 1 passed; 0 failed; 0 ignored; 1 filtered out\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0);
    let (none, stderr, status) = run(&built.binary, &["--filter", "zzz"]);
    assert_eq!(
        none, "running 0 tests\n\ntest result: ok; 0 passed; 0 failed; 0 ignored; 2 filtered out\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0);
}

// ---------------------------------------------------------------------------
// 17. P0-A follow-up: the three previously open array-move shapes.
//     Until this change each of these was check-pass/build-fail with a loud
//     `E0508`; the tests below fail on the old emitter and pass now.
// ---------------------------------------------------------------------------

/// OWN-5.4 through a nested array: `a[0][1]` is one nested pattern
/// (`let [[_, e], ..] = a;`), and chains of different depths are independent
/// (`a[0]` and `a[1][1]` each move their own element).
#[test]
fn audit_nested_array_element_moves_build_and_run() {
    if skip("audit_nested_array_element_moves_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-nested-array",
        r#"use std::io;
fn leaf(a: [[String; 2]; 2]) -> String {
    return a[0][1];
}

fn pair(a: [[String; 2]; 2]) -> (String, String) {
    let x = a[0][0];
    let y = a[1][1];
    return (x, y);
}

fn mixed(a: [[String; 2]; 2]) -> (String, [String; 2]) {
    let row = a[0];
    let leaf = a[1][1];
    return (leaf, row);
}

fn main() {
    let a = [[String::from("a0"), String::from("a1")], [String::from("b0"), String::from("b1")]];
    io::println(leaf(a).as_str());

    let b = [[String::from("a0"), String::from("a1")], [String::from("b0"), String::from("b1")]];
    let t = pair(b);
    io::println(t.0.as_str());
    io::println(t.1.as_str());

    let c = [[String::from("a0"), String::from("a1")], [String::from("b0"), String::from("b1")]];
    let u = mixed(c);
    io::println(u.0.as_str());
    io::println(u.1[0].as_str());
    io::println(u.1[1].as_str());
}
"#,
    );
    assert!(
        code.contains("let [[_, __rv_el_"),
        "a nested index chain is one nested pattern:\n{code}"
    );
    let built = must_compile(&code, "p0a-nested-array");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "a1\na0\nb1\nb1\na0\na1\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// An array place reached through a projection: a struct field (`h.items[i]`) and
/// a tuple element (`t.0[i]`). Moving the array field partially moves the struct,
/// which OWN-5.3 allows; sibling fields stay usable.
#[test]
fn audit_projected_array_element_moves_build_and_run() {
    if skip("audit_projected_array_element_moves_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-projected-array",
        r#"use std::io;
struct Holder {
    items: [String; 2],
    label: String,
}

fn field_move(h: Holder) -> String {
    return h.items[1];
}

fn field_pair(h: Holder) -> (String, String) {
    let x = h.items[0];
    let y = h.items[1];
    return (x, y);
}

fn field_keeps_sibling(h: Holder) -> (String, String) {
    let first = h.items[0];
    return (first, h.label);
}

fn tuple_move(t: ([String; 2], i32)) -> String {
    return t.0[0];
}

fn tuple_keeps_sibling(t: ([String; 2], i32)) -> (String, i32) {
    let x = t.0[1];
    let n = t.1;
    return (x, n);
}

fn main() {
    let a = Holder { items: [String::from("zero"), String::from("one")], label: String::from("!") };
    io::println(field_move(a).as_str());

    let b = Holder { items: [String::from("left"), String::from("right")], label: String::from("!") };
    let pair = field_pair(b);
    io::println(pair.0.as_str());
    io::println(pair.1.as_str());

    let c = Holder { items: [String::from("head"), String::from("tail")], label: String::from("!") };
    let kept = field_keeps_sibling(c);
    io::println(kept.0.as_str());
    io::println(kept.1.as_str());

    let t = ([String::from("x"), String::from("y")], 7);
    io::println(tuple_move(t).as_str());

    let u = ([String::from("x"), String::from("y")], 9);
    let sibling = tuple_keeps_sibling(u);
    io::println(sibling.0.as_str());
    io::println(sibling.1.to_string().as_str());
}
"#,
    );
    assert!(
        code.contains("= h.items;"),
        "the struct field is destructured as a place:\n{code}"
    );
    assert!(
        code.contains("= t.0;"),
        "the tuple element is destructured as a place:\n{code}"
    );
    let built = must_compile(&code, "p0a-projected-array");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "one\nleft\nright\nhead\n!\nx\ny\n9\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// Bindings are identified by declaration, not by name: a nested `let a` or a
/// top-level rebinding no longer blocks moving an element of the outer array.
/// A `for` binding is moved from inside the loop body, once per iteration.
#[test]
fn audit_shadowed_array_bindings_move_build_and_run() {
    if skip("audit_shadowed_array_bindings_move_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-shadowed-array",
        r#"use std::io;
fn shadowed(a: [String; 2]) -> String {
    if true {
        let a = String::from("inner");
        io::println(a.as_str());
    }
    return a[0];
}

fn rebound() -> String {
    let a = [String::from("old0"), String::from("old1")];
    io::println(a[0].as_str());
    let a = [String::from("new0"), String::from("new1")];
    return a[1];
}

fn rows(input: Vec<[String; 2]>) -> usize {
    let mut total: usize = 0;
    for row in input {
        let first = row[0];
        total = total + first.len();
    }
    return total;
}

fn main() {
    let a = [String::from("first"), String::from("second")];
    io::println(shadowed(a).as_str());
    io::println(rebound().as_str());
    let mut input: Vec<[String; 2]> = Vec::new();
    input.push([String::from("aa"), String::from("bb")]);
    input.push([String::from("ccc"), String::from("dd")]);
    io::println(rows(input).to_string().as_str());
}
"#,
    );
    assert!(
        code.contains("] = a; __rv_el_") && code.contains("] = row; __rv_el_"),
        "each binding of the shadowed name is moved from on its own:\n{code}"
    );
    let built = must_compile(&code, "p0a-shadowed-array");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "inner\nfirst\nold0\nnew1\n5\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 18. P0-A follow-up round 3: `match` payload array bindings (F2) and a
//     by-value `self` method receiver on an array element (F1).
// ---------------------------------------------------------------------------

/// F2: an array bound by a `match` arm pattern is a place like any other. A
/// block-bodied arm destructures before its first statement; an expression-bodied
/// arm uses the inline single-use form. Both were `E0508` before this change.
#[test]
fn audit_match_payload_array_moves_build_and_run() {
    if skip("audit_match_payload_array_moves_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-match-payload",
        r#"use std::io;
enum E {
    Items([String; 2]),
    Empty,
}

fn block_arm(e: E) -> String {
    match e {
        E::Items(a) => { return a[1]; }
        E::Empty => { return String::from("empty"); }
    }
}

fn expression_arm(e: E) -> String {
    match e {
        E::Items(a) => a[1],
        E::Empty => String::from("empty"),
    }
}

fn take_from_payload(e: E) -> String {
    match e {
        E::Items(a) => { return grab(a[0]); }
        E::Empty => { return String::from("empty"); }
    }
}

fn grab(s: String) -> String {
    return s;
}

fn main() {
    let a = E::Items([String::from("left"), String::from("right")]);
    io::println(block_arm(a).as_str());
    let b = E::Items([String::from("left"), String::from("right")]);
    io::println(expression_arm(b).as_str());
    let c = E::Items([String::from("left"), String::from("right")]);
    io::println(take_from_payload(c).as_str());
    let d = E::Empty;
    io::println(block_arm(d).as_str());
}
"#,
    );
    let built = must_compile(&code, "p0a-match-payload");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "right\nright\nleft\nempty\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// F1: a method that takes `self` by value moves its receiver, so calling it on an
/// array element is an element move (OWN-5.4). `&self`/`&mut self` receivers stay
/// reads. Both a constant and a dynamic index are covered.
#[test]
fn audit_by_value_self_receiver_on_array_element_build_and_run() {
    if skip("audit_by_value_self_receiver_on_array_element_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-self-receiver",
        r#"use std::io;
struct H {
    s: String,
}

impl H {
    fn take(self) -> String {
        return self.s;
    }

    fn peek(&self) -> usize {
        return self.s.len();
    }
}

fn constant(a: [H; 2]) -> String {
    return a[0].take();
}

fn dynamic(a: [H; 2], i: usize) -> String {
    return a[i].take();
}

fn twice(a: [H; 2]) -> (String, String) {
    let x = a[0].take();
    let y = a[1].take();
    return (x, y);
}

fn borrowed(a: [H; 2]) -> usize {
    return a[0].peek();
}

fn main() {
    let a = [H { s: String::from("zero") }, H { s: String::from("one") }];
    io::println(constant(a).as_str());
    let b = [H { s: String::from("zero") }, H { s: String::from("one") }];
    io::println(dynamic(b, 1).as_str());
    let c = [H { s: String::from("zero") }, H { s: String::from("one") }];
    let t = twice(c);
    io::println(t.0.as_str());
    io::println(t.1.as_str());
    let d = [H { s: String::from("zero") }, H { s: String::from("one") }];
    io::println(borrowed(d).to_string().as_str());
}
"#,
    );
    let built = must_compile(&code, "p0a-self-receiver");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "zero\none\nzero\none\n4\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 19. P0-A round 4: the last four `check`-pass / `build`-fail shapes.
//     Each of these was a loud rustc `E0508` before this change.
// ---------------------------------------------------------------------------

/// Shape 1: a dynamic index into a nested array. The constant prefix is
/// destructured once and each dynamic access continues inline from its slot
/// (`into_iter().nth(i)`); `a[i][j]` walks the two dynamic levels in order.
#[test]
fn audit_nested_dynamic_index_moves_build_and_run() {
    if skip("audit_nested_dynamic_index_moves_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-nested-dynamic",
        r#"use std::io;
fn at(a: [[String; 2]; 2], i: usize) -> String {
    return a[0][i];
}

fn both(a: [[String; 2]; 2], i: usize, j: usize) -> String {
    return a[i][j];
}

fn mixed(a: [[String; 2]; 2], i: usize) -> usize {
    let x = a[0][i];
    let y = a[1][0];
    return x.len() + y.len();
}

fn main() {
    let a = [[String::from("aa"), String::from("bb")], [String::from("ccc"), String::from("dd")]];
    io::println(at(a, 1).as_str());

    let b = [[String::from("aa"), String::from("bb")], [String::from("ccc"), String::from("dd")]];
    io::println(both(b, 1, 0).as_str());

    let c = [[String::from("aa"), String::from("bb")], [String::from("ccc"), String::from("dd")]];
    io::println(mixed(c, 1).to_string().as_str());
}
"#,
    );
    assert!(
        code.contains("__rv_idx_") && code.contains(".into_iter().nth("),
        "a dynamic level uses the bounded `into_iter().nth` form:\n{code}"
    );
    let built = must_compile(&code, "p0a-nested-dynamic");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "bb\nccc\n5\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// Shape 1, out-of-bounds: the lowered dynamic level panics with rustc's own
/// array-index text and exit code 1.
#[test]
fn audit_nested_dynamic_index_panics_like_rustc() {
    if skip("audit_nested_dynamic_index_panics_like_rustc") {
        return;
    }
    let code = generate_source(
        "p0a-nested-dynamic-oob",
        r#"use std::io;
fn at(a: [[String; 2]; 2], i: usize) -> String {
    return a[0][i];
}

fn main() {
    let a = [[String::from("x0"), String::from("x1")], [String::from("y0"), String::from("y1")]];
    io::println(at(a, 5).as_str());
}
"#,
    );
    let built = must_compile(&code, "p0a-nested-dynamic-oob");
    let (_stdout, stderr, status) = run(&built.binary, &[]);
    assert!(
        stderr.contains("index out of bounds: the len is 2 but the index is 5"),
        "expected rustc's array-index panic text, got: {stderr}"
    );
    assert_eq!(status, 1, "an index panic must exit 1: {stderr}");
}

/// Shape 2: an index chain whose root is not a place. An rvalue root
/// (`make()[i]`) is materialized once, then each step is applied; a path that
/// moves an array element before the indexed array (`a[0].0[1]`) materializes the
/// place once and descends through the projection.
#[test]
fn audit_non_place_array_roots_build_and_run() {
    if skip("audit_non_place_array_roots_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-non-place-root",
        r#"use std::io;
fn make() -> [String; 2] {
    return [String::from("x"), String::from("y")];
}

fn from_call(i: usize) -> String {
    return make()[i];
}

fn from_element_projection(a: [([String; 2], i32); 2]) -> String {
    return a[0].0[1];
}

fn from_second_element(a: [([String; 2], i32); 2]) -> String {
    return a[1].0[0];
}

struct Holder {
    items: [([String; 2], i32); 2],
}

fn from_field_projection(h: Holder) -> String {
    return h.items[0].0[1];
}

fn main() {
    io::println(from_call(1).as_str());

    let a = [([String::from("x0"), String::from("x1")], 1), ([String::from("y0"), String::from("y1")], 2)];
    io::println(from_element_projection(a).as_str());

    let b = [([String::from("x0"), String::from("x1")], 1), ([String::from("y0"), String::from("y1")], 2)];
    io::println(from_second_element(b).as_str());

    let h = Holder { items: [([String::from("x0"), String::from("x1")], 1), ([String::from("y0"), String::from("y1")], 2)] };
    io::println(from_field_projection(h).as_str());
}
"#,
    );
    assert!(
        code.contains("__rv_root_"),
        "a non-place root is materialized once:\n{code}"
    );
    let built = must_compile(&code, "p0a-non-place-root");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "y\nx1\ny0\nx1\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// Shape 3: several element moves in an expression-bodied `match` arm. The arm
/// body gets a block so the destructuring has a statement boundary.
#[test]
fn audit_expression_arm_multiple_moves_build_and_run() {
    if skip("audit_expression_arm_multiple_moves_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-arm-multi",
        r#"use std::io;
enum E {
    Items([String; 2]),
    Empty,
}

fn pair(e: E) -> (String, String) {
    match e {
        E::Items(a) => (a[0], a[1]),
        E::Empty => (String::from("x"), String::from("y")),
    }
}

fn lengths(e: E) -> usize {
    match e {
        E::Items(a) => a[0].len() + a[1].len(),
        E::Empty => 0,
    }
}

fn main() {
    let e = E::Items([String::from("left"), String::from("right")]);
    let t = pair(e);
    io::println(t.0.as_str());
    io::println(t.1.as_str());

    let f = E::Items([String::from("aa"), String::from("bbb")]);
    io::println(lengths(f).to_string().as_str());

    let empty = E::Empty;
    let u = pair(empty);
    io::println(u.0.as_str());
}
"#,
    );
    let built = must_compile(&code, "p0a-arm-multi");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "left\nright\n5\nx\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// Shape 4: a builtin method that consumes its receiver by value (STD-11.3:
/// `Option::{unwrap, unwrap_or, ok_or}`, `Result::{unwrap, unwrap_or, ok, err}`)
/// called on an array element is an element move; `is_*` receivers stay reads.
#[test]
fn audit_builtin_by_value_receiver_on_array_element_build_and_run() {
    if skip("audit_builtin_by_value_receiver_on_array_element_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-builtin-receiver",
        r#"use std::io;
fn unwrap_at(a: [Option<String>; 2]) -> String {
    return a[0].unwrap();
}

fn ok_of(a: [Result<String, Error>; 2]) -> Option<String> {
    return a[0].ok();
}

fn err_of(a: [Result<String, Error>; 2]) -> Option<Error> {
    return a[1].err();
}

fn unwrap_or_result(a: [Result<String, Error>; 2]) -> String {
    return a[0].unwrap_or(String::from("fallback"));
}

fn unwrap_or_result_err(a: [Result<String, Error>; 2]) -> String {
    return a[1].unwrap_or(String::from("fallback"));
}

fn unwrap_or_default(a: [Option<String>; 2]) -> (String, usize) {
    let first = a[0].unwrap_or(String::from("d"));
    let second = a[1].is_some();
    return (first, second.to_string().len());
}

fn main() {
    let a: [Option<String>; 2] = [Option::Some(String::from("v")), Option::None];
    io::println(unwrap_at(a).as_str());

    let r: [Result<String, Error>; 2] = [Result::Ok(String::from("ok-value")), Result::Err(Error::new("bad"))];
    let ok = ok_of(r);
    io::println(ok.unwrap_or(String::from("none")).as_str());

    let r2: [Result<String, Error>; 2] = [Result::Ok(String::from("ok-value")), Result::Err(Error::new("bad"))];
    let err = err_of(r2);
    io::println(err.is_some().to_string().as_str());

    let r3: [Result<String, Error>; 2] = [Result::Ok(String::from("ok-value")), Result::Err(Error::new("bad"))];
    io::println(unwrap_or_result(r3).as_str());

    let r4: [Result<String, Error>; 2] = [Result::Ok(String::from("ok-value")), Result::Err(Error::new("bad"))];
    io::println(unwrap_or_result_err(r4).as_str());

    let o: [Option<String>; 2] = [Option::None, Option::Some(String::from("v"))];
    let u = unwrap_or_default(o);
    io::println(u.0.as_str());
    io::println(u.1.to_string().as_str());
}
"#,
    );
    let built = must_compile(&code, "p0a-builtin-receiver");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "v\nok-value\ntrue\nok-value\nfallback\nd\n4\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 20. P0-A round 5: several descents that move elements of the same array place
//     (`a[0].0[1]` and `a[1].0[0]`, or a descent plus a read of another element).
//     One level-0 destructuring binds every element and each use continues from
//     its slot. Before this change both shapes were a loud rustc E0508.
// ---------------------------------------------------------------------------

#[test]
fn audit_shared_descent_slot_hoist_builds_and_runs() {
    if skip("audit_shared_descent_slot_hoist_builds_and_runs") {
        return;
    }
    let code = generate_source(
        "p0a-shared-descent",
        r#"use std::io;
fn two_descents(a: [([String; 2], i32); 2]) -> (String, String) {
    let x = a[0].0[1];
    let y = a[1].0[0];
    return (x, y);
}

fn descent_then_read(a: [([String; 2], i32); 2]) -> (String, i32) {
    let x = a[0].0[1];
    let n = a[1].1;
    return (x, n);
}

fn descent_and_element(a: [([String; 2], i32); 2]) -> (String, i32) {
    let x = a[0].0[1];
    let z = a[0].1;
    return (x, z);
}

fn single(a: [([String; 2], i32); 2]) -> String {
    return a[0].0[1];
}

fn main() {
    let a = [([String::from("x0"), String::from("x1")], 7), ([String::from("y0"), String::from("y1")], 8)];
    let t = two_descents(a);
    io::println(t.0.as_str());
    io::println(t.1.as_str());

    let b = [([String::from("x0"), String::from("x1")], 7), ([String::from("y0"), String::from("y1")], 8)];
    let v = descent_then_read(b);
    io::println(v.0.as_str());
    io::println(v.1.to_string().as_str());

    let c = [([String::from("x0"), String::from("x1")], 7), ([String::from("y0"), String::from("y1")], 8)];
    let u = descent_and_element(c);
    io::println(u.0.as_str());
    io::println(u.1.to_string().as_str());

    let d = [([String::from("x0"), String::from("x1")], 7), ([String::from("y0"), String::from("y1")], 8)];
    io::println(single(d).as_str());
}
"#,
    );
    assert!(
        code.contains("= a;") && code.contains("__rv_el_"),
        "the shared place is destructured once:\n{code}"
    );
    let built = must_compile(&code, "p0a-shared-descent");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "x1\ny0\nx1\n8\nx1\n7\nx1\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// 21. P0-A round 9: the two shapes that were still a loud rustc E0508 — descents
//     in two distinct branches of one `if`, and several descents in one nested
//     block — now share one level-0 destructuring anchored at the statement of the
//     binder's own block that contains them. The hoist is emitted before that
//     anchor, so the bindings are visible to every branch and to later statements
//     of the block. Also locks the ordering rule: a read in an *earlier* statement
//     of the block is left in place (it sees the intact place), a read at or after
//     the anchor is rewritten to the slot.
// ---------------------------------------------------------------------------

#[test]
fn audit_branch_and_nested_descents_build_and_run() {
    if skip("audit_branch_and_nested_descents_build_and_run") {
        return;
    }
    let code = generate_source(
        "p0a-branch-nested-descent",
        r#"use std::io;
fn pick(c: bool, a: [([String; 2], i32); 2]) -> String {
    if c {
        let x = a[0].0[1];
        return x;
    } else {
        let y = a[1].0[0];
        return y;
    }
}

fn nested(a: [([String; 2], i32); 2]) -> String {
    if true {
        let x = a[0].0[1];
        let y = a[1].0[0];
        io::println(y.as_str());
        return x;
    }
    return String::from("none");
}

fn mixed(a: [([String; 2], i32); 2]) -> (String, i32, i32) {
    let n = a[1].1;
    let x = a[0].0[1];
    let m = a[1].1;
    return (x, n, m);
}

fn order(c: bool) -> (String, i32) {
    let mut out = (String::from("none"), 0);
    if c {
        let a = [([String::from("x0"), String::from("x1")], 1), ([String::from("y0"), String::from("y1")], 2)];
        let n = a[1].1;
        let x = a[0].0[1];
        out = (x, n);
    }
    return out;
}

fn main() {
    let a = [([String::from("x0"), String::from("x1")], 1), ([String::from("y0"), String::from("y1")], 2)];
    io::println(pick(true, a).as_str());
    let b = [([String::from("x0"), String::from("x1")], 1), ([String::from("y0"), String::from("y1")], 2)];
    io::println(pick(false, b).as_str());
    let c = [([String::from("x0"), String::from("x1")], 1), ([String::from("y0"), String::from("y1")], 2)];
    io::println(nested(c).as_str());
    let d = [([String::from("x0"), String::from("x1")], 1), ([String::from("y0"), String::from("y1")], 2)];
    let t = mixed(d);
    io::println(t.0.as_str());
    io::println(t.1.to_string().as_str());
    io::println(t.2.to_string().as_str());
    let u = order(true);
    io::println(u.0.as_str());
    io::println(u.1.to_string().as_str());
}
"#,
    );
    let pick_at = code.find("fn pick(c: bool").expect("fn pick is missing");
    let move_at = code[pick_at..]
        .find("__rv_el_")
        .expect("no element pattern was emitted for the branched descents");
    let branch_at = code[pick_at..].find("if c {").expect("if c is missing");
    assert!(
        branch_at < move_at,
        "each branch moves its own element at the access; nothing is hoisted before the `if`:\n{code}"
    );
    let built = must_compile(&code, "p0a-branch-nested-descent");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(
        stdout, "x1\ny0\ny0\nx1\nx1\n2\n2\nx1\n2\n",
        "stderr: {stderr}\n--- generated ---\n{code}"
    );
    assert_eq!(status, 0, "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// D13 — staticité prouvée : la position du type `&str` dans le Rust généré
//
// La règle 1 (projection d'agrégat = `&'static str`) n'est utile que si le
// backend écrit `&'static str` là où Rust l'exige : un `&str` *imbriqué* dans un
// conteneur (`[&str; 2]`, `Option<&str>`, `Vec<&str>`) est toujours statique,
// seul le `&str` propre au paramètre garde sa durée de vie élidée.
// ---------------------------------------------------------------------------

#[test]
fn audit_d13_array_projection_emits_static_parameter_and_runs() {
    if skip("audit_d13_array_projection_emits_static_parameter_and_runs") {
        return;
    }
    let code = generate_source(
        "d13-array-projection",
        r#"use std::io;
fn pick(a: [&str; 2]) -> &str {
    return a[1];
}

fn main() {
    io::println(pick(["x", "y"]));
}
"#,
    );
    assert!(
        code.contains("[&'static str; 2]"),
        "a `&str` nested in a parameter container must be emitted `&'static str`:\n{code}"
    );
    assert!(
        !code.contains("[&str; 2]"),
        "the elided form must never appear inside a container:\n{code}"
    );
    let built = must_compile(&code, "d13-array-projection");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "y\n", "stderr: {stderr}");
    assert_eq!(status, 0, "stderr: {stderr}");
}

#[test]
fn audit_d13_top_level_str_parameter_stays_elided() {
    if skip("audit_d13_top_level_str_parameter_stays_elided") {
        return;
    }
    let code = generate_source(
        "d13-param-elision",
        r#"use std::io;
fn g(s: &str) {
    io::println(s);
}

fn main() {
    let t = String::from("x");
    g(t.as_str());
}
"#,
    );
    assert!(
        code.contains("fn g(s: &str)"),
        "a parameter's own `&str` must keep the elided lifetime (it receives \
`String::as_str`):\n{code}"
    );
    let built = must_compile(&code, "d13-param-elision");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "x\n", "stderr: {stderr}");
    assert_eq!(status, 0, "stderr: {stderr}");
}

#[test]
fn audit_d13_str_as_str_identity_compiles_and_runs() {
    if skip("audit_d13_str_as_str_identity_compiles_and_runs") {
        return;
    }
    // Before D13 the generator had no lowering for `str::as_str` (a checker
    // acceptance with no backend support). It is the identity on a `&str`.
    let code = generate_source(
        "d13-str-as-str",
        r#"use std::io;
fn main() {
    let t = "x";
    io::println(t.as_str());
}
"#,
    );
    let built = must_compile(&code, "d13-str-as-str");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(stdout, "x\n", "stderr: {stderr}");
    assert_eq!(status, 0, "stderr: {stderr}");
}

#[test]
fn audit_float_min_max_evaluate_each_operand_once_in_order() {
    if skip("audit_float_min_max_evaluate_each_operand_once_in_order") {
        return;
    }
    let code = generate_source(
        "math-min-max-operand-order",
        r#"use std::io;
use std::math;
fn left(value: f64) -> f64 {
    io::println("left");
    return value;
}

fn right(value: f64) -> f64 {
    io::println("right");
    return value;
}

fn main() {
    assert_eq(math::max(left(0.0), right(2.0)), 2.0);
    assert_eq(math::min(left(0.0), right(-2.0)), -2.0);
    assert_eq(math::max(left(-2.0), right(0.0)), 0.0);
    assert_eq(math::min(left(2.0), right(0.0)), 0.0);
}
"#,
    );
    let built = must_compile(&code, "math-min-max-operand-order");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "stderr: {stderr}");
    assert_eq!(stdout, "left\nright\n".repeat(4), "stderr: {stderr}");
}

#[test]
fn audit_float_min_max_temporary_avoids_user_constant_names() {
    if skip("audit_float_min_max_temporary_avoids_user_constant_names") {
        return;
    }
    let source = "use std::math;\nfn main() { assert_eq(math::max(-2.0, 0.0), 0.0); }";
    let code = generate_source("math-temporary-name", source);
    let temporary = code
        .split_once("let __rv_math_args_")
        .and_then(|(_, rest)| rest.split_once(" = "))
        .and_then(|(id, _)| id.parse::<u64>().ok())
        .map(|id| format!("__rv_math_args_{id}"))
        .expect("without a collision the temporary name ends in the numeric node ID");
    // A user constant named like the temporary used to be the collision this
    // test forced; LEX-4.6 now refuses the name, so no collision can arise.
    let source = format!("{source}\nconst {temporary}: i32 = -1;");
    let dir = TempDir::new("math-temporary-collision");
    std::fs::write(
        dir.path.join("ravum.toml"),
        "[package]\nname = \"math-temporary-collision\"\nversion = \"0.1.0\"\nedition = \"core-1.0\"\n",
    )
    .expect("cannot write the manifest");
    std::fs::create_dir_all(dir.path.join("src")).expect("cannot create src");
    std::fs::write(dir.path.join("src/main.rv"), &source).expect("cannot write the source");
    let loaded = ravum_lang_sema::loader::load_package_with_options(
        &dir.path,
        &ravum_lang_sema::loader::LoadOptions::default(),
    );
    let codes: Vec<&str> = loaded.diags.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E-LEX-RESERVED-IDENT"], "{source}");
}

#[test]
fn audit_float_guard_matches_record_and_nested_tuple_values() {
    if skip("audit_float_guard_matches_record_and_nested_tuple_values") {
        return;
    }
    let code = generate_source(
        "float-guard-record-tuple",
        r#"enum Event {
    Reading { coordinates: (f32, f64), count: i32 },
    Absent {},
}

fn classify(event: Event) -> i32 {
    match event {
        Event::Reading { coordinates: (1.25f32, -2.5f64), count: count } => count,
        Event::Absent {} => 3,
        _ => 0,
    }
}

fn main() {
    assert_eq(classify(Event::Reading { coordinates: (1.25f32, -2.5f64), count: 7 }), 7);
    assert_eq(classify(Event::Reading { coordinates: (1.25f32, 2.5f64), count: 7 }), 0);
    assert_eq(classify(Event::Reading { coordinates: (2.25f32, -2.5f64), count: 7 }), 0);
    assert_eq(classify(Event::Absent {}), 3);
}
"#,
    );
    let built = must_compile(&code, "float-guard-record-tuple");
    let (_, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "stderr: {stderr}");
}

#[test]
fn audit_float_guard_temporaries_do_not_capture_user_bindings() {
    if skip("audit_float_guard_temporaries_do_not_capture_user_bindings") {
        return;
    }
    let code = generate_source(
        "float-guard-hygiene",
        r#"const __ravum_flt_0_: i32 = 5;

fn classify(pair: (f64, i32), __ravum_match_scrutinee: i32, __ravum_flt_0: i32) -> i32 {
    match pair {
        (1.5, __ravum_flt_0) => __ravum_flt_0 + __ravum_match_scrutinee,
        (2.5, _) => __ravum_flt_0 + __ravum_flt_0_,
        _ => __ravum_match_scrutinee,
    }
}

fn main() {
    assert_eq(classify((1.5, 7), 3, 11), 10);
    assert_eq(classify((2.5, 7), 3, 11), 16);
    assert_eq(classify((0.5, 7), 3, 11), 3);
}
"#,
    );
    let built = must_compile(&code, "float-guard-hygiene");
    let (_, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "stderr: {stderr}");
}

/// A place reached through an explicit dereference is rooted at that
/// dereference. The ownership guard asked the checker for a binding identity
/// on the dereference itself and refused to generate code for a program that
/// `check` accepts: `(*q)[0]`, `(*q).n`.
#[test]
fn audit_places_under_an_explicit_dereference_are_generated_and_run() {
    if skip("audit_places_under_an_explicit_dereference_are_generated_and_run") {
        return;
    }
    let code = generate_source(
        "explicit-deref-places",
        r#"struct P { n: i32 }

fn bump(a: &mut i32) {
    *a = *a + 1;
}

fn through_array(q: &mut [i32; 2]) -> i32 {
    (*q)[0] = 5;
    bump(&mut (*q)[1]);
    return (*q)[0] + (*q)[1];
}

fn through_struct(q: &mut P) -> i32 {
    (*q).n = 7;
    bump(&mut (*q).n);
    return (*q).n;
}

fn main() {
    let mut a = [1, 2];
    assert_eq(through_array(&mut a), 8);
    let mut p = P { n: 1 };
    assert_eq(through_struct(&mut p), 8);
}
"#,
    );
    let built = must_compile(&code, "explicit-deref-places");
    let (_stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
}

/// Array-element paths followed by more projections, while another element
/// of the same array is moved: a field or tuple field moved out of an element,
/// a field of an element borrowed exclusively and read, a nested constant
/// index, a nested computed index. Each lowering is checked by running it.
#[test]
fn audit_element_paths_with_trailing_projections_run_correctly() {
    if skip("audit_element_paths_with_trailing_projections_run_correctly") {
        return;
    }
    let code = generate_source(
        "element-path-projections",
        r#"use std::io;
struct P { name: String, n: i32 }

fn take(s: String) -> usize {
    return s.len();
}

fn bump(n: &mut i32) {
    *n = *n + 1;
}

fn main() {
    let mut a = [P { name: String::from("ab"), n: 1 }, P { name: String::from("cde"), n: 2 }];
    let moved = a[0].name;
    bump(&mut a[1].n);
    assert_eq(a[1].name.len(), 3);
    assert_eq(take(moved), 2);
    assert_eq(a[1].n, 3);
    let t = [(String::from("x"), String::from("yy")), (String::from("z"), String::from("w"))];
    let u = t[1].1;
    assert_eq(take(u), 1);
    let g = [[String::from("p"), String::from("qq")], [String::from("r"), String::from("s")]];
    let h = g[1][1];
    assert_eq(g[0][1].len(), 2);
    assert_eq(take(h), 1);
    let i: usize = 1;
    let m = [[String::from("aaa"), String::from("b")], [String::from("c"), String::from("dd")]];
    let n = m[0][i];
    assert_eq(take(n), 1);
    io::println("ok");
}
"#,
    );
    assert!(
        code.contains("ref mut __rv_el_"),
        "an exclusive element borrow is lowered"
    );
    assert!(
        code.contains("into_iter().nth("),
        "a computed nested index is lowered"
    );
    let built = must_compile(&code, "element-path-projections");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// Projections after a computed index (`a[i].t.0`, `l[i][1]`) consume the
/// array and keep projecting the selected value; a borrow through an element
/// of a partially moved array (`b[1].t.0`) keeps its trailing projections.
#[test]
fn audit_projections_after_a_computed_index_and_a_partial_move_run_correctly() {
    if skip("audit_projections_after_a_computed_index_and_a_partial_move_run_correctly") {
        return;
    }
    let code = generate_source(
        "element-path-computed-projections",
        r#"use std::io;
struct S { n: String, t: (String, i32) }

fn main() {
    let i: usize = 1;
    let a = [S { n: String::from("x"), t: (String::from("y"), 1) }, S { n: String::from("z"), t: (String::from("ww"), 2) }];
    let m = a[i].t.0;
    assert_eq(m.len(), 2);
    let l = [[String::from("p"), String::from("q")], [String::from("r"), String::from("sss")]];
    let j = l[i][1];
    assert_eq(j.len(), 3);
    let b = [S { n: String::from("xxxx"), t: (String::from("y"), 1) }, S { n: String::from("z"), t: (String::from("vvvvv"), 2) }];
    let k = b[0].n;
    assert_eq(b[1].t.0.len(), 5);
    assert_eq(k.len(), 4);
    io::println("ok");
}
"#,
    );
    assert!(
        code.contains("into_iter().nth("),
        "a computed index is lowered"
    );
    let built = must_compile(&code, "element-path-computed-projections");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// check => build: a type nested 100 levels deep used to resolve to `Error`
/// past 64 levels (no diagnostic), and generation then failed with
/// "attempted to generate the recovered error type". The type here sits
/// exactly at the normative bound (TYP-1.7, depth 100: 99 `Option`s around
/// `i32`); one level more is `E-TYP-DEPTH`.
#[test]
fn audit_a_type_nested_at_the_depth_bound_builds_and_runs() {
    if skip("audit_a_type_nested_at_the_depth_bound_builds_and_runs") {
        return;
    }
    let mut ty = String::from("i32");
    let mut pattern = String::from("_");
    for _ in 0..99 {
        ty = format!("Option<{ty}>");
        pattern = format!("Some({pattern})");
    }
    let source = format!(
        "use std::io;\nfn main() {{\n    let x: {ty} = None;\n    let y = x;\n    \
         match y {{\n        {pattern} => {{ }}\n        _ => {{ io::println(\"ok\"); }}\n    }}\n}}\n"
    );
    let code = generate_source("deep-type", &source);
    let built = must_compile(&code, "deep-type");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// TYP-1.7 past the bound, end to end: the 128-level shapes the depth audits
/// used before the bound existed are refused with exactly one `E-TYP-DEPTH`
/// (no panic, no stack overflow, no generation of the error type).
#[test]
fn audit_types_nested_128_levels_are_refused_with_one_depth_diagnostic() {
    let depth = 128;
    let ty = (0..depth).fold(String::from("i32"), |acc, _| format!("Option<{acc}>"));
    let pattern = (0..depth).fold(String::from("_"), |acc, _| format!("Some({acc})"));
    let written = format!(
        "fn main() {{\n    let x: {ty} = None;\n    \
         match x {{\n        {pattern} => {{ }}\n        _ => {{ }}\n    }}\n}}\n"
    );
    assert_eq!(checker_codes("deep-type-128", &written), ["E-TYP-DEPTH"]);
    let mut body = String::from("    let a0 = 1;\n");
    for i in 1..=depth {
        body.push_str(&format!("    let a{i} = Some(a{});\n", i - 1));
    }
    let inferred = format!("fn main() {{\n{body}    match a{depth} {{ _ => {{ }} }}\n}}\n");
    assert_eq!(
        checker_codes("deep-inferred-128", &inferred),
        ["E-TYP-DEPTH"]
    );
    let bool_ty = (0..depth).fold(String::from("bool"), |acc, _| format!("Option<{acc}>"));
    let signature = format!("fn f(_t: {bool_ty}) -> usize {{ 0 }}\nfn main() {{ }}\n");
    assert_eq!(checker_codes("deep-param-128", &signature), ["E-TYP-DEPTH"]);
}

/// Expression shapes no corpus program generated: a one-element tuple, an
/// exponent float literal, a unit variant called with `()`, and a valueless
/// `return` as the `else` value of an `if` expression.
#[test]
fn audit_rare_expression_shapes_build_and_run() {
    if skip("audit_rare_expression_shapes_build_and_run") {
        return;
    }
    let code = generate_source(
        "rare-expression-shapes",
        r#"use std::io;
enum E { A, B(i32) }

fn g(c: bool) {
    let y = if c { 1 } else { return };
    drop(y);
}

fn main() {
    let t = (1,);
    let x = 1.5;
    let y = 2e3;
    let e = E::A();
    match e {
        E::A => { io::println("a"); }
        E::B(n) => { drop(n); }
    }
    g(false);
    assert_eq(t.0, 1);
    assert(x < y);
    io::println("ok");
}
"#,
    );
    assert!(
        code.contains("(1i32,)"),
        "a one-element tuple keeps its comma"
    );
    let built = must_compile(&code, "rare-expression-shapes");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "a\nok\n");
}

/// G-6.42: block arms followed by tuple patterns and a negative literal arm,
/// without commas, run as written (the block is not called on the next arm).
#[test]
fn audit_block_arms_without_commas_before_tuple_and_negative_arms_run() {
    if skip("audit_block_arms_without_commas_before_tuple_and_negative_arms_run") {
        return;
    }
    let code = generate_source(
        "block-arms-without-commas",
        r#"use std::io;
fn classify(p: (bool, bool)) -> i32 {
    match p {
        (true, true) => { return 3; }
        (true, false) => { return 2; }
        (false, x) => { if x { return 1; } return 0; }
    }
}

fn sign(n: i32) -> i32 {
    match n {
        0 => if true { 10 } else { 11 }
        -1 => { 20 }
        _ => { 30 }
    }
}

fn main() {
    assert_eq(classify((true, true)), 3);
    assert_eq(classify((true, false)), 2);
    assert_eq(classify((false, true)), 1);
    assert_eq(sign(0), 10);
    assert_eq(sign(-1), 20);
    assert_eq(sign(5), 30);
    io::println("ok");
}
"#,
    );
    let built = must_compile(&code, "block-arms-without-commas");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// A constant used as a `match` pattern, and a builtin text parser called on
/// a borrowed `String`. The constant is named by a path: a bare `C` pattern is
/// a binding (G-6.38, see
/// `audit_locals_named_like_a_module_constant_bind_as_written`).
#[test]
fn audit_constant_patterns_and_borrowed_string_arguments_run() {
    if skip("audit_constant_patterns_and_borrowed_string_arguments_run") {
        return;
    }
    let code = generate_source(
        "constant-patterns",
        r#"use std::io;
use std::string;
const C: i32 = 1;

fn k(n: i32) -> i32 {
    match n {
        crate::C => { 10 }
        _ => { 20 }
    }
}

fn main() {
    assert_eq(k(1), 10);
    assert_eq(k(2), 20);
    let s = String::from("4");
    let t = string::parse_i64(&s);
    drop(t);
    io::println("ok");
}
"#,
    );
    let built = must_compile(&code, "constant-patterns");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// A borrow through an element of a partially moved array, followed by a
/// `Vec` index (computed and literal): the steps after the constant run are
/// applied to the `ref` binding.
#[test]
fn audit_borrow_of_a_partially_moved_element_followed_by_a_vec_index_runs() {
    if skip("audit_borrow_of_a_partially_moved_element_followed_by_a_vec_index_runs") {
        return;
    }
    let code = generate_source(
        "partially-moved-element-vec-index",
        r#"use std::io;
struct S { n: String, v: Vec<String> }
fn len_of(s: &String) -> usize { s.len() }
fn main() {
    let mut v0: Vec<String> = Vec::new();
    v0.push(String::from("q"));
    let mut v1: Vec<String> = Vec::new();
    v1.push(String::from("rrr"));
    let b = [S { n: String::from("x"), v: v0 }, S { n: String::from("y"), v: v1 }];
    let k = b[0].n;
    let i: usize = 0;
    assert_eq(len_of(&b[1].v[i]), 3);
    assert_eq(b[1].v[0].len(), 3);
    assert_eq(k.len(), 1);
    io::println("ok");
}
"#,
    );
    assert!(
        code.contains("ref __rv_el_"),
        "the element is borrowed by a ref binding"
    );
    let built = must_compile(&code, "partially-moved-element-vec-index");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// Item shapes no other in-process test generated: an empty struct, an extern
/// function without a return value, test functions inside and outside a
/// module. The program runs, then its test runner runs both tests.
#[test]
fn audit_empty_struct_unit_extern_and_module_tests_run() {
    if skip("audit_empty_struct_unit_extern_and_module_tests_run") {
        return;
    }
    let source = r#"use std::io;
struct Empty {}

struct P { n: i32 }

impl P {
    fn k(&self) -> i32 {
        return self.n + 4;
    }
}

extern "C" {
    fn srand(seed: u32);
    fn abs(x: i32) -> i32;
}

mod inner {
    test fn inner_test() {
        assert_eq(1 + 1, 2);
    }
}

test fn outer_test() {
    assert_eq(2, 2);
}

fn main() {
    let e = Empty {};
    drop(e);
    let p = P { n: 1 };
    assert_eq(p.k(), 5);
    unsafe {
        srand(7);
    };
    let a = unsafe { abs(-3) };
    assert_eq(a, 3);
    io::println("ok");
}
"#;
    let code = generate_source("item-shapes", source);
    assert!(
        code.contains("struct Empty {}"),
        "the empty struct is emitted as such"
    );
    let built = must_compile(&code, "item-shapes");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");

    let tests = generate_source_with(
        "item-shapes-tests",
        source,
        &GenOptions {
            test_mode: true,
            ..GenOptions::default()
        },
    );
    assert!(
        tests.contains("inner::inner_test"),
        "a module test is named by its path"
    );
    let built = must_compile(&tests, "item-shapes-tests");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "both tests pass: {stdout}{stderr}");
    assert!(stdout.contains("2 passed"), "{stdout}");
}

/// A borrow through a runtime index of a partially moved nested array, followed
/// by a field and a tuple step (`&a[0][i].n`, `&a[0][i].t.0`): the constant run
/// is a `ref` binding and the later steps are applied to it.
#[test]
fn audit_borrow_after_a_runtime_index_of_a_partially_moved_array_runs() {
    if skip("audit_borrow_after_a_runtime_index_of_a_partially_moved_array_runs") {
        return;
    }
    let code = generate_source(
        "borrow-after-runtime-index",
        r#"use std::io;
struct S { n: String, t: (String, i32) }
fn mk(s: &str) -> S { S { n: String::from(s), t: (String::from(s), 1) } }
fn show(s: &String) { io::println(s); }
fn main() {
    let i: usize = 1;
    let a = [[mk("a"), mk("b")], [mk("c"), mk("d")]];
    let x = a[1][0].n;
    show(&a[0][i].n);
    show(&a[0][i].t.0);
    show(&x);
}
"#,
    );
    assert!(code.contains("})[i].n)"), "{code}");
    assert!(code.contains("})[i].t.0)"), "{code}");
    let built = must_compile(&code, "borrow-after-runtime-index");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "b\nb\nc\n");
}

/// Array element paths whose projections go through a reference (`self.a[0]`
/// with `&self`, `t.0[1]` with a `&` tuple) or through a `Vec` index before the
/// fixed-size array (`v[0].a[1]`): no pattern slot exists for those steps, and
/// the plain indexing form is emitted.
#[test]
fn audit_element_paths_through_references_and_vec_indexes_run() {
    if skip("audit_element_paths_through_references_and_vec_indexes_run") {
        return;
    }
    let code = generate_source(
        "element-paths-through-refs",
        r#"use std::io;
struct S { a: [String; 2] }
impl S { fn first(&self) -> usize { self.a[0].len() } }
fn tup(t: &([String; 2], i32)) -> usize { t.0[1].len() }
fn main() {
    let s = S { a: [String::from("ab"), String::from("c")] };
    let t = ([String::from("x"), String::from("yz")], 3);
    let mut v: Vec<S> = Vec::new();
    v.push(S { a: [String::from("abc"), String::from("d")] });
    io::println(&s.first().to_string());
    io::println(&tup(&t).to_string());
    io::println(&v[0].a[0].len().to_string());
}
"#,
    );
    let built = must_compile(&code, "element-paths-through-refs");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "2\n2\n3\n");
}

/// A literal index past the end of a fixed-size array, on an element that is
/// moved out, panics at run time like a copied or borrowed element does; the
/// generated code used to keep a plain `a[3]` that rustc refuses (E0508).
#[test]
fn audit_moving_an_element_at_a_literal_index_out_of_range_panics_at_run_time() {
    if skip("audit_moving_an_element_at_a_literal_index_out_of_range_panics_at_run_time") {
        return;
    }
    for (label, source, len, index) in [
        (
            "move-out-of-range-root",
            "use std::io;\nfn main() { let a = [String::from(\"a\")]; let x = a[3]; io::println(&x); }",
            1,
            3,
        ),
        (
            "move-out-of-range-nested",
            "use std::io;\nstruct S { n: String }\n\
             fn main() { let i: usize = 0; \
             let a = [[S { n: String::from(\"a\") }, S { n: String::from(\"b\") }]]; \
             let x = a[i][5].n; io::println(&x); }",
            2,
            5,
        ),
    ] {
        let code = generate_panicking_source(label, source);
        let built = must_compile(&code, label);
        let (stdout, stderr, status) = run(&built.binary, &[]);
        assert_ne!(status, 0, "{label}: the program must panic");
        assert_eq!(stdout, "", "{label}");
        assert!(
            stderr.contains(&format!(
                "index out of bounds: the len is {len} but the index is {index}"
            )),
            "{label}: {stderr}"
        );
    }
}

/// Re-initialising an element at a literal index past the end panics at run
/// time after evaluating the value, whether or not the move it restores ran;
/// code generation used to stop with an internal error.
#[test]
fn audit_reinitialising_an_element_at_a_literal_index_out_of_range_panics_at_run_time() {
    if skip("audit_reinitialising_an_element_at_a_literal_index_out_of_range_panics_at_run_time") {
        return;
    }
    let code = generate_panicking_source(
        "reinit-out-of-range",
        r#"use std::io;
fn value() -> String { io::println("value"); String::from("b") }
fn pick(c: bool) {
    let mut a = [String::from("a")];
    if c { let x = a[3]; io::println(&x); }
    a[3] = value();
    io::println(&a[0]);
}
fn main() { pick(false); }
"#,
    );
    let built = must_compile(&code, "reinit-out-of-range");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_ne!(status, 0, "the program must panic");
    assert_eq!(stdout, "value\n");
    assert!(
        stderr.contains("index out of bounds: the len is 1 but the index is 3"),
        "{stderr}"
    );
}

/// Re-initialising an array element of a struct whose other field was moved
/// out: the moved field does not block the rebuild of the array.
#[test]
fn audit_reinit_of_an_array_field_next_to_a_moved_field_runs() {
    if skip("audit_reinit_of_an_array_field_next_to_a_moved_field_runs") {
        return;
    }
    let code = generate_source(
        "reinit-array-field-next-to-moved-field",
        r#"use std::io;
struct P { arr: [String; 2], n: String }
fn main() {
    let mut p = P { arr: [String::from("a"), String::from("b")], n: String::from("n") };
    let x = p.n;
    let y = p.arr[0];
    p.arr[0] = String::from("c");
    io::println(&x);
    io::println(&y);
    io::println(&p.arr[0]);
    io::println(&p.arr[1]);
}
"#,
    );
    let built = must_compile(&code, "reinit-array-field-next-to-moved-field");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "n\na\nc\nb\n");
}

/// A match over an `Option` nested 100 levels deep, made exhaustive by a
/// `None` arm at every level instead of a wildcard, is accepted and runs; the
/// coverage check used to give up past 64 levels and report
/// E-TYP-NONEXHAUSTIVE on it. The scrutinee sits at the normative bound
/// (TYP-1.7, depth 100).
#[test]
fn audit_an_exhaustive_match_at_the_depth_bound_deep_builds_and_runs() {
    if skip("audit_an_exhaustive_match_at_the_depth_bound_deep_builds_and_runs") {
        return;
    }
    let depth = 99;
    let wrap = |inner: &str, levels: usize| {
        (0..levels).fold(inner.to_string(), |acc, _| format!("Some({acc})"))
    };
    let ty = (0..depth).fold(String::from("bool"), |acc, _| format!("Option<{acc}>"));
    let mut arms = vec![
        format!("{} => 1", wrap("true", depth)),
        format!("{} => 2", wrap("false", depth)),
    ];
    arms.extend((0..depth).map(|level| format!("{} => {}", wrap("None", level), level + 3)));
    let source = format!(
        "use std::io;\nfn f(t: {ty}) -> usize {{ match t {{ {} }} }}\n\
         fn main() {{ io::println(&f(Some(None)).to_string()); }}\n",
        arms.join(", ")
    );
    let code = generate_source("deep-exhaustive-match", &source);
    let built = must_compile(&code, "deep-exhaustive-match");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "4\n");
}

/// G-6.38: an `IDENT` pattern always binds. A local, a parameter or a match
/// binding named like a constant of its module used to be emitted as is, and
/// rustc read it as that constant: `match b { T => 1, false => 2 }` returned 2
/// for `false`, `let T = 5;` and `fn g(T: i32)` were refused (E0005). Such a
/// local is now emitted under another name; `crate::T` still names the
/// constant. A user name cannot collide with the generated one: `_rv_` is
/// reserved (LEX-4.6).
#[test]
fn audit_locals_named_like_a_module_constant_bind_as_written() {
    if skip("audit_locals_named_like_a_module_constant_bind_as_written") {
        return;
    }
    let code = generate_source(
        "locals-named-like-constants",
        r#"use std::io;
const T: bool = true;
const N: i32 = 3;
struct U;
fn pick(b: bool) -> i32 { match b { T => 1, false => 2 } }
fn g(N: i32) -> i32 { N + 1 }
fn unit(n: i32) -> i32 { match n { U => U * 10 } }
mod m { pub const K: i32 = 3; pub fn h(K: i32) -> i32 { match K { K => K * 2 } } }
fn main() {
    io::println(&pick(false).to_string());
    let mut N = 5;
    N = N + 1;
    io::println(&N.to_string());
    io::println(&g(N).to_string());
    io::println(&crate::N.to_string());
    io::println(&unit(4).to_string());
    io::println(&m::h(4).to_string());
}
"#,
    );
    let built = must_compile(&code, "locals-named-like-constants");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert!(code.contains("let mut N_rv_local: i32 = 5i32;"), "{code}");
    assert_eq!(stdout, "1\n6\n7\n3\n40\n8\n");
}

/// A generic argument checked before its type parameter is bound is expected
/// as an inference variable: `g(Some(7), 1)` for `g<T>(Option<T>, T)` and
/// `h(Vec::new(), 5)` for `h<T>(Vec<T>, T)` used to be refused with
/// E-TYP-MISMATCH (`Option<i32>` against a bare `Option<T>`).
#[test]
fn audit_a_generic_argument_before_its_parameter_is_bound_builds_and_runs() {
    if skip("audit_a_generic_argument_before_its_parameter_is_bound_builds_and_runs") {
        return;
    }
    let code = generate_source(
        "generic-argument-before-binding",
        r#"use std::io;
fn g<T>(a: Option<T>, b: T) -> T { match a { Some(x) => x, None => b } }
fn h<T>(a: Vec<T>, b: T) -> usize { let mut v = a; v.push(b); return v.len(); }
fn main() {
    let x = g(Some(7), 1);
    let y = g(None, 3);
    let n = h(Vec::new(), 5);
    if x == 7 && y == 3 && n == 1 { io::println("ok"); } else { io::println("bad"); }
}
"#,
    );
    let built = must_compile(&code, "generic-argument-before-binding");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// Every constant comparison is evaluated: `true == true`, `'a' < 'b'` and
/// `"a" == "a"` used to be accepted by `check` with no value, and code
/// generation then stopped on a missing `Facts::consts` entry.
#[test]
fn audit_constant_comparisons_of_every_kind_build_and_run() {
    if skip("audit_constant_comparisons_of_every_kind_build_and_run") {
        return;
    }
    let code = generate_source(
        "constant-comparisons",
        r#"use std::io;
const A: bool = true == true;
const B: bool = 'a' < 'b';
const C: bool = "a" == "a";
const D: bool = 1 != 1;
const E: bool = 'z' <= 'a';
const F: bool = false != true;
fn main() {
    if A && B && C && !D && !E && F { io::println("ok"); } else { io::println("bad"); }
}
"#,
    );
    let built = must_compile(&code, "constant-comparisons");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// A one-element tuple pattern keeps its trailing comma (`(a,)`) and a float
/// written with an exponent only (`1e3`) gets its type suffix.
#[test]
fn audit_one_element_tuple_patterns_and_exponent_floats_run() {
    if skip("audit_one_element_tuple_patterns_and_exponent_floats_run") {
        return;
    }
    let code = generate_source(
        "one-tuple-pattern",
        r#"use std::io;
fn main() {
    let x = 1e3;
    let t = (5,);
    match t { (a,) => { if a == 5 && x > 999.5 { io::println("ok"); } } }
}
"#,
    );
    let built = must_compile(&code, "one-tuple-pattern");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// `& | ^` on two `bool` constants are evaluated: they used to be accepted
/// by `check` with no value, and code generation stopped on a missing
/// `Facts::consts` entry.
#[test]
fn audit_boolean_bitwise_constants_build_and_run() {
    if skip("audit_boolean_bitwise_constants_build_and_run") {
        return;
    }
    let code = generate_source(
        "boolean-bitwise-constants",
        r#"use std::io;
const A: bool = true & false;
const B: bool = true | false;
const C: bool = true ^ true;
const D: bool = (6 & 3) == 2;
fn main() {
    if !A && B && !C && D { io::println("ok"); } else { io::println("bad"); }
}
"#,
    );
    let built = must_compile(&code, "boolean-bitwise-constants");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// Branch types unify their inference variables in either order: a first
/// branch `Vec::new()` or `None` takes the type of the next one. These used
/// to be refused (`if` branches / match arms "have different types") while
/// the mirrored order was accepted.
#[test]
fn audit_branch_inference_works_in_either_order() {
    if skip("audit_branch_inference_works_in_either_order") {
        return;
    }
    let code = generate_source(
        "branch-inference-order",
        r#"use std::io;
fn pick(t: bool) -> usize {
    let a: Vec<i32> = Vec::new();
    let c = if t { Vec::new() } else { a };
    return c.len();
}
fn both(t: bool) -> usize {
    let a = Vec::new();
    let b = Vec::new();
    let c = if t { a } else { b };
    let d: Vec<i32> = c;
    return d.len();
}
fn first_none(t: bool) -> i32 {
    let c = match t { true => None, false => Some(4) };
    return c.unwrap_or(1);
}
fn main() {
    if pick(true) == 0 && both(false) == 0 && first_none(true) == 1 && first_none(false) == 4 {
        io::println("ok");
    } else {
        io::println("bad");
    }
}
"#,
    );
    let built = must_compile(&code, "branch-inference-order");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}

/// `string::parse_i64` takes a text reference (`&String` coerces, a literal
/// is one) and a one-element tuple pattern holding a float is matched through
/// its guard.
#[test]
fn audit_text_parsing_and_float_tuple_patterns_run() {
    if skip("audit_text_parsing_and_float_tuple_patterns_run") {
        return;
    }
    let code = generate_source(
        "parse-and-float-tuple",
        r#"use std::io;
use std::string;
fn main() {
    let s = String::from("42");
    let n = string::parse_i64(&s);
    let m = string::parse_i64("7");
    let t = (1.5,);
    let k = match t { (1.5,) => 1, _ => 0 };
    match n {
        Ok(v) => { if v == 42 && k == 1 && m.unwrap_or(0) == 7 { io::println("ok"); } }
        Err(e) => { io::println("err"); }
    }
}
"#,
    );
    let built = must_compile(&code, "parse-and-float-tuple");
    let (stdout, stderr, status) = run(&built.binary, &[]);
    assert_eq!(status, 0, "the program must run to completion: {stderr}");
    assert_eq!(stdout, "ok\n");
}
