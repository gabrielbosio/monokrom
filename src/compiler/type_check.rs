use std::collections::{HashMap, HashSet};

use crate::compiler::ast::{self, BinOp, Expr, ExprKind, Span, TypeExpr, UnaryOp};
use crate::compiler::bytecode::FP_ONE;
use crate::compiler::error::CompileError;
use crate::compiler::hir::*;
use crate::config::PROGRAM_REGION_END;

struct IntrinsicSig {
    op: Intrinsic,
    params: Vec<HirType>,
    ret: HirType,
}

struct GlobalInfo {
    ty: HirType,
    address: u16,
}

#[derive(Clone)]
struct LocalBinding {
    id: LocalId,
    ty: HirType,
}

#[derive(Clone)]
enum VarLookup {
    Local(LocalBinding),
    Global(HirType),
}

struct TypeCheckCtx {
    structs: Vec<HirStruct>,
    globals: HashMap<String, GlobalInfo>,
    functions: HashMap<String, (Vec<HirType>, HirType)>,
    intrinsics: HashMap<String, IntrinsicSig>,
    scopes: Vec<HashMap<String, LocalBinding>>,
    string_pool: Vec<String>,
    next_global_addr: u16,
    next_local_id: u32,
    errors: Vec<CompileError>,
    address_taken_ids: HashSet<LocalId>,
}

impl TypeCheckCtx {
    fn new() -> Self {
        let mut ctx = Self {
            structs: Vec::new(),
            globals: HashMap::new(),
            functions: HashMap::new(),
            intrinsics: HashMap::new(),
            scopes: Vec::new(),
            string_pool: Vec::new(),
            next_global_addr: 0,
            next_local_id: 0,
            errors: Vec::new(),
            address_taken_ids: HashSet::new(),
        };
        ctx.register_intrinsics();
        // Index 0 is the zero value of str, so it must always be the empty
        // string. Zeroed strings are represented as a string index of 0.
        ctx.intern_string("");
        ctx
    }

    fn register_intrinsics(&mut self) {
        use HirType::*;
        use Intrinsic::*;
        let sigs: Vec<(&str, Intrinsic, Vec<HirType>, HirType)> = vec![
            ("pset", Pset, vec![Int, Int, Int], Void),
            ("pget", Pget, vec![Int, Int], Int),
            ("cls", Cls, vec![Int], Void),
            ("line", Line, vec![Int, Int, Int, Int, Int], Void),
            ("rect", Rect, vec![Int, Int, Int, Int, Int], Void),
            ("circ", Circ, vec![Int, Int, Int, Int], Void),
            ("spr", Spr, vec![Int, Int, Int, Bool, Bool], Void),
            ("palt", Palt, vec![Int], Void),
            ("prints", Prints, vec![Str, Int, Int, Int], Void),
            ("printi", Printi, vec![Int, Int, Int, Int], Void),
            ("printu", Printu, vec![Uint, Int, Int, Int], Void),
            ("btn", Btn, vec![Int], Bool),
            ("btnp", Btnp, vec![Int], Bool),
            ("sfx", Sfx, vec![Int, Int], Void),
            ("peek", Peek, vec![Uint], Int),
            ("poke", Poke, vec![Uint, Int], Void),
            ("sin", Sin, vec![Fixed], Fixed),
            ("cos", Cos, vec![Fixed], Fixed),
            ("sqrt", Sqrt, vec![Fixed], Fixed),
            ("abs", Abs, vec![Int], Int),
            ("min", Min, vec![Int, Int], Int),
            ("max", Max, vec![Int, Int], Int),
            ("minu", Minu, vec![Uint, Uint], Uint),
            ("maxu", Maxu, vec![Uint, Uint], Uint),
            ("flip", Flip, vec![], Void),
            ("tracei", Tracei, vec![Int], Void),
            ("traceu", Traceu, vec![Uint], Void),
            ("traces", Traces, vec![Str], Void),
            ("time", Time, vec![], Int),
            ("rnd", Rnd, vec![Int], Int),
            ("rndu", Rndu, vec![Uint], Uint),
            ("exp", Exp, vec![Fixed], Fixed),
            ("log", Log, vec![Fixed], Fixed),
            ("pow", Pow, vec![Fixed, Fixed], Fixed),
            ("atan2", Atan2, vec![Fixed, Fixed], Fixed),
            ("ftoi", Ftoi, vec![Fixed], Int),
            ("itof", Itof, vec![Int], Fixed),
            ("ftou", Ftou, vec![Fixed], Uint),
            ("utof", Utof, vec![Uint], Fixed),
            ("itou", Itou, vec![Int], Uint),
            ("utoi", Utoi, vec![Uint], Int),
            ("tracef", Tracef, vec![Fixed], Void),
            ("printf", Printf, vec![Fixed, Int, Int, Int], Void),
            ("mget", Mget, vec![Int, Int], Int),
            ("mset", Mset, vec![Int, Int, Int], Void),
            ("map", Map, vec![Int, Int, Int, Int, Int, Int], Void),
            ("save", Save, vec![], Bool),
            ("load", Load, vec![], Bool),
        ];
        for (name, op, params, ret) in sigs {
            self.intrinsics
                .insert(name.to_string(), IntrinsicSig { op, params, ret });
        }
    }

    fn error(&mut self, msg: impl Into<String>) {
        self.errors.push(CompileError::new(msg));
    }

    fn error_at(&mut self, span: Span, msg: impl Into<String>) {
        self.errors.push(CompileError::with_span(msg, span));
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn declare_local(&mut self, name: &str, ty: HirType, span: Option<Span>) -> LocalId {
        if self
            .scopes
            .last()
            .map(|scope| scope.contains_key(name))
            .unwrap_or(false)
        {
            let message = format!("redeclaration of '{name}' in the same scope");
            match span {
                Some(span) => self.error_at(span, message),
                None => self.error(message),
            }
        }
        let id = LocalId(self.next_local_id);
        self.next_local_id += 1;
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), LocalBinding { id, ty });
        }
        id
    }

    fn lookup_var(&self, name: &str) -> Option<VarLookup> {
        // Search local scopes (innermost first)
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.get(name) {
                return Some(VarLookup::Local(binding.clone()));
            }
        }
        // Search globals
        if let Some(info) = self.globals.get(name) {
            return Some(VarLookup::Global(info.ty.clone()));
        }
        None
    }

    fn resolve_type(&mut self, ty: &TypeExpr) -> HirType {
        match ty {
            TypeExpr::Int => HirType::Int,
            TypeExpr::Uint => HirType::Uint,
            TypeExpr::Fixed => HirType::Fixed,
            TypeExpr::Bool => HirType::Bool,
            TypeExpr::Str => HirType::Str,
            TypeExpr::Void => HirType::Void,
            TypeExpr::Array(elem, size) => {
                let elem_ty = self.resolve_type(elem);
                if matches!(&elem_ty, HirType::Ref(_)) {
                    self.error("array element type cannot be ref".to_string());
                }
                if *size < 0 || *size > i16::MAX as i32 {
                    self.error(format!(
                        "array size out of range: {size} (max {})",
                        i16::MAX
                    ));
                    HirType::Array(Box::new(elem_ty), 0)
                } else {
                    HirType::Array(Box::new(elem_ty), *size as i16)
                }
            }
            TypeExpr::Ref(inner) => {
                let inner_ty = self.resolve_type(inner);
                if matches!(&inner_ty, HirType::Ref(_)) {
                    self.error("nested ref types are not allowed".to_string());
                }
                HirType::Ref(Box::new(inner_ty))
            }
            TypeExpr::Named(name) => {
                if self.structs.iter().any(|s| s.name == *name) {
                    HirType::Struct(name.clone())
                } else {
                    self.error(format!("unknown type: {name}"));
                    HirType::Void
                }
            }
        }
    }

    fn intern_string(&mut self, s: &str) -> u16 {
        if let Some(idx) = self.string_pool.iter().position(|x| x == s) {
            idx as u16
        } else {
            let idx = self.string_pool.len() as u16;
            self.string_pool.push(s.to_string());
            idx
        }
    }

    fn alloc_global(&mut self, ty: &HirType) -> u16 {
        let addr = self.next_global_addr;
        self.next_global_addr += type_size(ty, &self.structs);
        if self.next_global_addr as usize > PROGRAM_REGION_END {
            self.error(format!(
                "global variables exceed memory limit (0x{:04X} > 0x{:04X})",
                self.next_global_addr, PROGRAM_REGION_END
            ));
        }
        addr
    }

    fn check_expr(&mut self, expr: &Expr) -> HirExpr {
        let span = expr.span;
        match &expr.kind {
            ExprKind::IntLit(n) => {
                if *n < i16::MIN as i32 || *n > i16::MAX as i32 {
                    self.error_at(
                        span,
                        format!(
                            "integer literal out of range: {n} (range {} to {})",
                            i16::MIN,
                            i16::MAX
                        ),
                    );
                    HirExpr {
                        kind: HirExprKind::IntLit(0),
                        ty: HirType::Int,
                    }
                } else {
                    HirExpr {
                        kind: HirExprKind::IntLit(*n as i16),
                        ty: HirType::Int,
                    }
                }
            }
            ExprKind::UintLit(n) => {
                if *n < 0 || *n > u16::MAX as i32 {
                    self.error_at(
                        span,
                        format!("uint literal out of range: {n} (range 0 to {})", u16::MAX),
                    );
                    HirExpr {
                        kind: HirExprKind::UintLit(0),
                        ty: HirType::Uint,
                    }
                } else {
                    HirExpr {
                        kind: HirExprKind::UintLit(*n as u16),
                        ty: HirType::Uint,
                    }
                }
            }
            ExprKind::FixedLit(s) => {
                let val = parse_fixed(s).unwrap_or_else(|| {
                    self.error_at(
                        span,
                        format!(
                            "fixed literal out of range: {s} (range {} to {})",
                            i16::MIN as f64 / FP_ONE as f64,
                            i16::MAX as f64 / FP_ONE as f64
                        ),
                    );
                    0
                });
                HirExpr {
                    kind: HirExprKind::FixedLit(val),
                    ty: HirType::Fixed,
                }
            }
            ExprKind::FixedRaw(n) => HirExpr {
                kind: HirExprKind::FixedLit(*n),
                ty: HirType::Fixed,
            },
            ExprKind::BoolLit(b) => HirExpr {
                kind: HirExprKind::BoolLit(*b),
                ty: HirType::Bool,
            },
            ExprKind::StrLit(s) => {
                let idx = self.intern_string(s);
                HirExpr {
                    kind: HirExprKind::StrLit(idx),
                    ty: HirType::Str,
                }
            }
            ExprKind::Ident(name) => {
                if let Some(resolved) = self.lookup_var(name) {
                    match resolved {
                        VarLookup::Local(binding) => HirExpr {
                            kind: HirExprKind::Var(binding.id),
                            ty: binding.ty,
                        },
                        VarLookup::Global(ty) => HirExpr {
                            kind: HirExprKind::Global(name.clone()),
                            ty,
                        },
                    }
                } else {
                    self.error_at(span, format!("undeclared variable: {name}"));
                    HirExpr {
                        // Errors prevent lowering, so this placeholder never
                        // reaches code generation.
                        kind: HirExprKind::Var(LocalId(u32::MAX)),
                        ty: HirType::Void,
                    }
                }
            }
            ExprKind::BinOp { op, lhs, rhs } => self.check_binop(*op, lhs, rhs, span),
            ExprKind::UnaryOp { op, expr: e } => self.check_unaryop(*op, e, span),
            ExprKind::Call { func, args } => self.check_call(func, args, span),
            ExprKind::Index { expr: e, index } => self.check_index(e, index, span),
            ExprKind::FieldAccess { expr: e, field } => self.check_field_access(e, field, span),
            ExprKind::Ref(inner) => {
                let hir_inner = self.check_expr(inner);
                if !is_lvalue(&inner.kind) {
                    self.error_at(span, "ref requires an lvalue (variable, field, or index)");
                }
                let result_ty = if matches!(&hir_inner.ty, HirType::Ref(_)) {
                    // Forwarding: ref of ref var keeps the same ref type (no nesting)
                    hir_inner.ty.clone()
                } else {
                    // The source took this local's address, so materialize it in the frame
                    if let HirExprKind::Var(id) = &hir_inner.kind {
                        self.address_taken_ids.insert(*id);
                    }
                    HirType::Ref(Box::new(hir_inner.ty.clone()))
                };
                HirExpr {
                    kind: HirExprKind::AddrOf(Box::new(hir_inner)),
                    ty: result_ty,
                }
            }
        }
    }

    fn check_binop(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr, span: Span) -> HirExpr {
        let lhs_hir = self.check_expr(lhs);
        let rhs_hir = self.check_expr(rhs);
        let lhs_ty = deref_type(&lhs_hir.ty);
        let rhs_ty = deref_type(&rhs_hir.ty);

        let is_comparison = matches!(
            op,
            BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Gt | BinOp::Leq | BinOp::Geq
        );
        let is_logical = matches!(op, BinOp::And | BinOp::Or);
        let is_bitwise = matches!(
            op,
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr
        );

        if is_bitwise {
            if *lhs_ty != HirType::Int && *lhs_ty != HirType::Uint {
                self.error_at(
                    span,
                    format!("bitwise operation requires int or uint, got {}", lhs_hir.ty),
                );
            }
            if *rhs_ty != HirType::Int && *rhs_ty != HirType::Uint {
                self.error_at(
                    span,
                    format!("bitwise operation requires int or uint, got {}", rhs_hir.ty),
                );
            }
            if lhs_ty != rhs_ty {
                self.error_at(
                    span,
                    format!("type mismatch: {} vs {}", lhs_hir.ty, rhs_hir.ty),
                );
            }
            let result_ty = if *lhs_ty == HirType::Uint {
                HirType::Uint
            } else {
                HirType::Int
            };
            HirExpr {
                kind: HirExprKind::BinOp {
                    op,
                    lhs: Box::new(lhs_hir),
                    rhs: Box::new(rhs_hir),
                },
                ty: result_ty,
            }
        } else if is_logical {
            if *lhs_ty != HirType::Bool {
                self.error_at(span, format!("expected bool, got {}", lhs_hir.ty));
            }
            if *rhs_ty != HirType::Bool {
                self.error_at(span, format!("expected bool, got {}", rhs_hir.ty));
            }
            HirExpr {
                kind: HirExprKind::BinOp {
                    op,
                    lhs: Box::new(lhs_hir),
                    rhs: Box::new(rhs_hir),
                },
                ty: HirType::Bool,
            }
        } else {
            if lhs_ty != rhs_ty {
                self.error_at(
                    span,
                    format!("type mismatch: {} vs {}", lhs_hir.ty, rhs_hir.ty),
                );
            }
            let is_arithmetic = !is_comparison;
            if is_arithmetic
                && *lhs_ty != HirType::Int
                && *lhs_ty != HirType::Uint
                && *lhs_ty != HirType::Fixed
            {
                self.error_at(span, format!("arithmetic on {}", lhs_hir.ty));
            }
            let result_ty = if is_comparison {
                HirType::Bool
            } else {
                lhs_ty.clone()
            };
            HirExpr {
                kind: HirExprKind::BinOp {
                    op,
                    lhs: Box::new(lhs_hir),
                    rhs: Box::new(rhs_hir),
                },
                ty: result_ty,
            }
        }
    }

    fn check_unaryop(&mut self, op: UnaryOp, expr: &Expr, span: Span) -> HirExpr {
        let inner = self.check_expr(expr);
        let inner_ty = deref_type(&inner.ty);
        match op {
            UnaryOp::Neg => {
                if *inner_ty != HirType::Int && *inner_ty != HirType::Fixed {
                    self.error_at(span, format!("cannot negate {}", inner.ty));
                }
                let ty = inner_ty.clone();
                HirExpr {
                    kind: HirExprKind::UnaryOp {
                        op,
                        expr: Box::new(inner),
                    },
                    ty,
                }
            }
            UnaryOp::Not => {
                if *inner_ty != HirType::Bool {
                    self.error_at(span, format!("'not' requires bool, got {}", inner.ty));
                }
                HirExpr {
                    kind: HirExprKind::UnaryOp {
                        op,
                        expr: Box::new(inner),
                    },
                    ty: HirType::Bool,
                }
            }
            UnaryOp::BitNot => {
                if *inner_ty != HirType::Int && *inner_ty != HirType::Uint {
                    self.error_at(span, format!("'~' requires int or uint, got {}", inner.ty));
                }
                let ty = inner_ty.clone();
                HirExpr {
                    kind: HirExprKind::UnaryOp {
                        op,
                        expr: Box::new(inner),
                    },
                    ty,
                }
            }
        }
    }

    fn check_call(&mut self, func: &Expr, args: &[Expr], span: Span) -> HirExpr {
        // Check if it's an intrinsic or user function
        if let ExprKind::Ident(name) = &func.kind {
            // Try intrinsic first
            if let Some(sig) = self.intrinsics.get(name) {
                let op = sig.op;
                let expected_params = sig.params.clone();
                let ret = sig.ret.clone();
                if args.len() != expected_params.len() {
                    self.error_at(
                        span,
                        format!(
                            "{name}: expected {} args, got {}",
                            expected_params.len(),
                            args.len()
                        ),
                    );
                }
                let mut hir_args = Vec::new();
                for (i, arg) in args.iter().enumerate() {
                    let hir_arg = self.check_expr(arg);
                    if let Some(expected) = expected_params.get(i) {
                        if !type_matches(&hir_arg.ty, expected) {
                            self.error_at(
                                arg.span,
                                format!(
                                    "{name} arg {}: expected {}, got {}",
                                    i + 1,
                                    expected,
                                    hir_arg.ty
                                ),
                            );
                        }
                    }
                    hir_args.push(hir_arg);
                }
                return HirExpr {
                    kind: HirExprKind::Intrinsic { op, args: hir_args },
                    ty: ret,
                };
            }

            // Try user function
            if let Some((param_types, ret_type)) = self.functions.get(name).cloned() {
                if args.len() != param_types.len() {
                    self.error_at(
                        span,
                        format!(
                            "{name}: expected {} args, got {}",
                            param_types.len(),
                            args.len()
                        ),
                    );
                }
                let mut hir_args = Vec::new();
                for (i, arg) in args.iter().enumerate() {
                    let hir_arg = self.check_expr(arg);
                    if let Some(expected) = param_types.get(i) {
                        if matches!(expected, HirType::Ref(_)) {
                            // Ref param: arg must be Ref(T) (explicit ref or forwarding)
                            if hir_arg.ty != *expected {
                                self.error_at(
                                    arg.span,
                                    format!(
                                        "{name} arg {}: expected {}, got {} (use 'ref' at call site)",
                                        i + 1,
                                        expected,
                                        hir_arg.ty
                                    ),
                                );
                            }
                        } else {
                            // Non-ref param: accept exact match or auto-deref
                            if !type_matches(&hir_arg.ty, expected) {
                                self.error_at(
                                    arg.span,
                                    format!(
                                        "{name} arg {}: expected {}, got {}",
                                        i + 1,
                                        expected,
                                        hir_arg.ty
                                    ),
                                );
                            }
                        }
                    }
                    hir_args.push(hir_arg);
                }
                return HirExpr {
                    kind: HirExprKind::Call {
                        name: name.clone(),
                        args: hir_args,
                    },
                    ty: ret_type,
                };
            }

            self.error_at(span, format!("unknown function: {name}"));
            let hir_args: Vec<HirExpr> = args.iter().map(|a| self.check_expr(a)).collect();
            return HirExpr {
                kind: HirExprKind::Call {
                    name: name.clone(),
                    args: hir_args,
                },
                ty: HirType::Void,
            };
        }

        // Non-ident call (e.g. expr(), not supported but handle gracefully)
        self.error_at(span, "only named function calls are supported".to_string());
        let hir_args: Vec<HirExpr> = args.iter().map(|a| self.check_expr(a)).collect();
        HirExpr {
            kind: HirExprKind::Call {
                name: "<unknown>".to_string(),
                args: hir_args,
            },
            ty: HirType::Void,
        }
    }

    fn check_index(&mut self, expr: &Expr, index: &Expr, span: Span) -> HirExpr {
        let base = self.check_expr(expr);
        let idx = self.check_expr(index);
        if !type_matches(&idx.ty, &HirType::Int) {
            self.error_at(span, format!("index must be int, got {}", idx.ty));
        }
        let base_ty = deref_type(&base.ty);
        let elem_ty = match base_ty {
            HirType::Array(elem, _) => *elem.clone(),
            other => {
                self.error_at(span, format!("cannot index into {}", other));
                HirType::Void
            }
        };
        HirExpr {
            kind: HirExprKind::Index {
                expr: Box::new(base),
                index: Box::new(idx),
            },
            ty: elem_ty,
        }
    }

    fn check_field_access(&mut self, expr: &Expr, field: &str, span: Span) -> HirExpr {
        let base = self.check_expr(expr);
        let base_ty = deref_type(&base.ty);
        let struct_name = match base_ty {
            HirType::Struct(name) => name.clone(),
            other => {
                self.error_at(span, format!("cannot access field on {}", other));
                return HirExpr {
                    kind: HirExprKind::FieldAccess {
                        expr: Box::new(base),
                        field: field.to_string(),
                        offset: 0,
                    },
                    ty: HirType::Void,
                };
            }
        };
        if let Some(s) = self.structs.iter().find(|s| s.name == struct_name) {
            if let Some(f) = s.fields.iter().find(|f| f.name == field) {
                let ty = f.ty.clone();
                let offset = f.offset;
                return HirExpr {
                    kind: HirExprKind::FieldAccess {
                        expr: Box::new(base),
                        field: field.to_string(),
                        offset,
                    },
                    ty,
                };
            }
            self.error_at(span, format!("struct {struct_name} has no field '{field}'"));
        }
        HirExpr {
            kind: HirExprKind::FieldAccess {
                expr: Box::new(base),
                field: field.to_string(),
                offset: 0,
            },
            ty: HirType::Void,
        }
    }

    fn check_stmt(&mut self, stmt: &ast::Stmt) -> HirStmt {
        let span = stmt.span;
        match &stmt.kind {
            ast::StmtKind::VarDecl { name, ty, value } => {
                let hir_ty = self.resolve_type(ty);
                if matches!(&hir_ty, HirType::Ref(_)) && value.is_none() {
                    self.error_at(
                        span,
                        format!("{name}: ref declaration requires an initializer"),
                    );
                }
                let hir_value = value.as_ref().map(|v| {
                    let hv = self.check_expr(v);
                    // Allow auto-deref: Ref(T) value for T declared type
                    if !type_matches(&hv.ty, &hir_ty) {
                        self.error_at(span, format!("{name}: expected {}, got {}", hir_ty, hv.ty));
                    }
                    hv
                });
                let id = self.declare_local(name, hir_ty.clone(), Some(span));
                HirStmt::VarDecl {
                    id,
                    name: name.clone(),
                    ty: hir_ty,
                    value: hir_value,
                }
            }
            ast::StmtKind::Assign { target, value } => {
                // Infer-declare: `y = 10` inside a function defines a new local
                if let ExprKind::Ident(name) = &target.kind {
                    if self.lookup_var(name).is_none() {
                        let hir_value = self.check_expr(value);
                        // Auto-deref for inference unless explicit ref
                        let ty = if matches!(&hir_value.kind, HirExprKind::AddrOf(_)) {
                            hir_value.ty.clone()
                        } else {
                            deref_type(&hir_value.ty).clone()
                        };
                        let id = self.declare_local(name, ty.clone(), Some(span));
                        return HirStmt::VarDecl {
                            id,
                            name: name.clone(),
                            ty,
                            value: Some(hir_value),
                        };
                    }
                }
                let hir_target = self.check_expr(target);
                let hir_value = self.check_expr(value);
                if !is_lvalue(&target.kind) {
                    self.error_at(
                        span,
                        "assignment requires an lvalue (variable, field, or index)",
                    );
                } else if let HirType::Ref(inner) = &hir_target.ty {
                    // Ref target: accept Ref(T) (rebind) or T (write-through)
                    if hir_value.ty != hir_target.ty && hir_value.ty != **inner {
                        self.error_at(
                            span,
                            format!("assign: {} vs {}", hir_target.ty, hir_value.ty),
                        );
                    }
                } else {
                    // Non-ref target: accept exact match or auto-deref
                    if !type_matches(&hir_value.ty, &hir_target.ty) {
                        self.error_at(
                            span,
                            format!("assign: {} vs {}", hir_target.ty, hir_value.ty),
                        );
                    }
                }
                HirStmt::Assign {
                    target: hir_target,
                    value: hir_value,
                }
            }
            ast::StmtKind::If {
                cond,
                body,
                else_ifs,
                else_body,
            } => {
                let hir_cond = self.check_expr(cond);
                if !type_matches(&hir_cond.ty, &HirType::Bool) {
                    self.error_at(cond.span, format!("if: expected bool, got {}", hir_cond.ty));
                }
                self.push_scope();
                let hir_body = self.check_stmts(body);
                self.pop_scope();
                let hir_else_ifs: Vec<(HirExpr, Vec<HirStmt>)> = else_ifs
                    .iter()
                    .map(|(c, b)| {
                        let hc = self.check_expr(c);
                        if !type_matches(&hc.ty, &HirType::Bool) {
                            self.error_at(c.span, format!("else if: expected bool, got {}", hc.ty));
                        }
                        self.push_scope();
                        let hb = self.check_stmts(b);
                        self.pop_scope();
                        (hc, hb)
                    })
                    .collect();
                self.push_scope();
                let hir_else = self.check_stmts(else_body);
                self.pop_scope();
                HirStmt::If {
                    cond: hir_cond,
                    body: hir_body,
                    else_ifs: hir_else_ifs,
                    else_body: hir_else,
                }
            }
            ast::StmtKind::While { cond, body } => {
                let hir_cond = self.check_expr(cond);
                if !type_matches(&hir_cond.ty, &HirType::Bool) {
                    self.error_at(
                        cond.span,
                        format!("while: expected bool, got {}", hir_cond.ty),
                    );
                }
                self.push_scope();
                let hir_body = self.check_stmts(body);
                self.pop_scope();
                HirStmt::While {
                    cond: hir_cond,
                    body: hir_body,
                }
            }
            ast::StmtKind::ForIn {
                index,
                elem,
                elem_is_ref,
                iter,
                body,
            } => {
                let hir_iter = self.check_expr(iter);
                let elem_ty = match deref_type(&hir_iter.ty) {
                    HirType::Array(elem, _) => *elem.clone(),
                    other => {
                        self.error_at(iter.span, format!("for-in: expected array, got {}", other));
                        HirType::Void
                    }
                };
                self.push_scope();
                let index_id = if index != "_" {
                    Some(self.declare_local(index, HirType::Int, Some(span)))
                } else {
                    None
                };
                let elem_id = if elem != "_" {
                    let bind_ty = if *elem_is_ref {
                        HirType::Ref(Box::new(elem_ty.clone()))
                    } else {
                        elem_ty.clone()
                    };
                    Some(self.declare_local(elem, bind_ty, Some(span)))
                } else {
                    None
                };
                self.push_scope();
                let hir_body = self.check_stmts(body);
                self.pop_scope();
                self.pop_scope();
                HirStmt::ForIn {
                    index: index_id,
                    index_name: index.clone(),
                    elem: elem_id,
                    elem_name: elem.clone(),
                    elem_ty,
                    elem_is_ref: *elem_is_ref,
                    iter: hir_iter,
                    body: hir_body,
                }
            }
            ast::StmtKind::ForRange {
                var,
                start,
                end,
                inclusive,
                body,
            } => {
                let hir_start = self.check_expr(start);
                let hir_end = self.check_expr(end);
                let start_ty = deref_type(&hir_start.ty).clone();
                let end_ty = deref_type(&hir_end.ty).clone();
                let var_ty = if start_ty == HirType::Int && end_ty == HirType::Int {
                    HirType::Int
                } else if start_ty == HirType::Uint && end_ty == HirType::Uint {
                    HirType::Uint
                } else {
                    if start_ty != end_ty {
                        self.error_at(
                            span,
                            format!(
                                "for: start and end must have the same type, got {} and {}",
                                start_ty, end_ty
                            ),
                        );
                    } else {
                        self.error_at(
                            span,
                            format!("for: range bounds must be int or uint, got {start_ty}"),
                        );
                    }
                    HirType::Int
                };
                self.push_scope();
                let var_id = self.declare_local(var, var_ty.clone(), Some(span));
                self.push_scope();
                let hir_body = self.check_stmts(body);
                self.pop_scope();
                self.pop_scope();
                HirStmt::ForRange {
                    var: var_id,
                    var_name: var.clone(),
                    var_ty,
                    start: hir_start,
                    end: hir_end,
                    inclusive: *inclusive,
                    body: hir_body,
                }
            }
            ast::StmtKind::Return(expr) => {
                let hir_expr = expr.as_ref().map(|e| self.check_expr(e));
                HirStmt::Return(hir_expr)
            }
            ast::StmtKind::Expression(expr) => {
                let hir_expr = self.check_expr(expr);
                HirStmt::Expression(hir_expr)
            }
            ast::StmtKind::Break => HirStmt::Break,
            ast::StmtKind::Continue => HirStmt::Continue,
        }
    }

    fn check_stmts(&mut self, stmts: &[ast::Stmt]) -> Vec<HirStmt> {
        stmts.iter().map(|s| self.check_stmt(s)).collect()
    }

    fn check_global_stmt(&mut self, stmt: &ast::Stmt) -> Option<HirStmt> {
        let span = stmt.span;
        match &stmt.kind {
            ast::StmtKind::VarDecl { name, ty, value } => {
                let hir_ty = self.resolve_type(ty);
                if matches!(&hir_ty, HirType::Ref(_)) {
                    self.error_at(span, "global variables cannot be ref");
                }
                let hir_value = value.as_ref().map(|v| {
                    let hv = self.check_expr(v);
                    if hv.ty != hir_ty {
                        self.error_at(span, format!("{name}: expected {}, got {}", hir_ty, hv.ty));
                    }
                    hv
                });
                if self.globals.contains_key(name) {
                    self.error_at(span, format!("global '{name}' is already declared"));
                    return None;
                }
                let addr = self.alloc_global(&hir_ty);
                self.globals.insert(
                    name.clone(),
                    GlobalInfo {
                        ty: hir_ty.clone(),
                        address: addr,
                    },
                );
                hir_value.map(|value| HirStmt::Assign {
                    target: HirExpr {
                        kind: HirExprKind::Global(name.clone()),
                        ty: hir_ty,
                    },
                    value,
                })
            }
            ast::StmtKind::Assign { target, value } => {
                // Untyped global assignment: `x = 5`
                if let ExprKind::Ident(name) = &target.kind {
                    if !self.globals.contains_key(name) {
                        // New global, infer type from RHS
                        let hir_value = self.check_expr(value);
                        let ty = hir_value.ty.clone();
                        let addr = self.alloc_global(&ty);
                        self.globals.insert(
                            name.clone(),
                            GlobalInfo {
                                ty: ty.clone(),
                                address: addr,
                            },
                        );
                        return Some(HirStmt::Assign {
                            target: HirExpr {
                                kind: HirExprKind::Global(name.clone()),
                                ty,
                            },
                            value: hir_value,
                        });
                    }
                }
                // Re-assignment to existing global, or complex target
                Some(self.check_stmt(stmt))
            }
            _ => Some(self.check_stmt(stmt)),
        }
    }
}

pub fn lower_to_hir(module: &ast::Module) -> Result<HirModule, Vec<CompileError>> {
    let mut ctx = TypeCheckCtx::new();

    // Pass 1: Register structs
    for item in &module.items {
        if let ast::TopLevel::Struct(s) = item {
            let mut fields = Vec::new();
            let mut offset: u16 = 0;
            for f in &s.fields {
                let ty = ctx.resolve_type(&f.ty);
                if matches!(&ty, HirType::Ref(_)) {
                    ctx.error(format!("struct field '{}' cannot be ref", f.name));
                }
                let field_size = type_size(&ty, &ctx.structs);
                fields.push(HirStructField {
                    name: f.name.clone(),
                    ty,
                    offset,
                });
                offset += field_size;
            }
            ctx.structs.push(HirStruct {
                name: s.name.clone(),
                fields,
                size: offset,
            });
        }
    }

    // Pass 2: Register function signatures
    for item in &module.items {
        if let ast::TopLevel::Function(f) = item {
            if ctx.functions.contains_key(&f.name) {
                ctx.error_at(f.span, format!("function '{}' is already defined", f.name));
                continue;
            }
            let param_types: Vec<HirType> =
                f.params.iter().map(|p| ctx.resolve_type(&p.ty)).collect();
            let ret_type = f
                .ret_type
                .as_ref()
                .map(|t| ctx.resolve_type(t))
                .unwrap_or(HirType::Void);
            ctx.functions
                .insert(f.name.clone(), (param_types, ret_type));
        }
    }

    // Pass 3: Process globals
    let mut hir_globals = Vec::new();
    let mut global_init = Vec::new();
    for item in &module.items {
        if let ast::TopLevel::Global(stmt) = item {
            if let Some(hir_stmt) = ctx.check_global_stmt(stmt) {
                global_init.push(hir_stmt);
            }
        }
    }
    // Build HirGlobal list from registered globals
    for item in &module.items {
        if let ast::TopLevel::Global(stmt) = item {
            let name = match &stmt.kind {
                ast::StmtKind::VarDecl { name, .. } => Some(name.clone()),
                ast::StmtKind::Assign { target, .. } => {
                    if let ExprKind::Ident(name) = &target.kind {
                        Some(name.clone())
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(name) = name {
                if let Some(info) = ctx.globals.get(&name) {
                    // Avoid duplicates
                    if !hir_globals.iter().any(|g: &HirGlobal| g.name == name) {
                        hir_globals.push(HirGlobal {
                            name: name.clone(),
                            ty: info.ty.clone(),
                            address: info.address,
                        });
                    }
                }
            }
        }
    }

    // Locals declared by top-level control flow are lowered into main's
    // prologue, so they need to be part of main's local inventory.
    let mut global_init_locals = Vec::new();
    collect_local_bindings(
        &[],
        &global_init,
        &ctx.address_taken_ids,
        &mut global_init_locals,
    );

    // Pass 4: Check function bodies
    let mut hir_functions = Vec::new();
    let mut seen_funcs: HashSet<String> = HashSet::new();
    for item in &module.items {
        if let ast::TopLevel::Function(f) = item {
            if !seen_funcs.insert(f.name.clone()) {
                continue;
            }
            let (param_types, ret_type) = ctx.functions.get(&f.name).cloned().unwrap();
            if matches!(&ret_type, HirType::Ref(_)) {
                ctx.error(format!("{}: cannot return ref", f.name));
            }
            ctx.address_taken_ids.clear();
            ctx.push_scope();
            let mut params = Vec::new();
            for (i, p) in f.params.iter().enumerate() {
                let ty = param_types[i].clone();
                let id = ctx.declare_local(&p.name, ty.clone(), Some(p.span));
                params.push(HirParam {
                    id,
                    name: p.name.clone(),
                    ty,
                });
            }
            let body = ctx.check_stmts(&f.body);

            let mut locals = if f.name == "main" {
                global_init_locals.clone()
            } else {
                Vec::new()
            };
            collect_local_bindings(&params, &body, &ctx.address_taken_ids, &mut locals);

            // Check return type
            check_returns(&body, &ret_type, &mut ctx);
            if ret_type != HirType::Void && !always_returns(&body) {
                ctx.error(format!("{}: not all paths return a value", f.name));
            }

            ctx.pop_scope();
            hir_functions.push(HirFunc {
                name: f.name.clone(),
                params,
                ret_type,
                locals,
                body,
            });
        }
    }

    if ctx.errors.is_empty() {
        Ok(HirModule {
            structs: ctx.structs,
            globals: hir_globals,
            functions: hir_functions,
            global_init,
            string_pool: ctx.string_pool,
        })
    } else {
        Err(ctx.errors)
    }
}

fn collect_local_bindings(
    params: &[HirParam],
    stmts: &[HirStmt],
    address_taken: &HashSet<LocalId>,
    locals: &mut Vec<HirLocal>,
) {
    for param in params {
        locals.push(HirLocal {
            id: param.id,
            name: param.name.clone(),
            ty: param.ty.clone(),
            address_taken: address_taken.contains(&param.id),
        });
    }
    collect_stmt_bindings(stmts, address_taken, locals);
}

fn collect_stmt_bindings(
    stmts: &[HirStmt],
    address_taken: &HashSet<LocalId>,
    locals: &mut Vec<HirLocal>,
) {
    for stmt in stmts {
        match stmt {
            HirStmt::VarDecl { id, name, ty, .. } => {
                locals.push(HirLocal {
                    id: *id,
                    name: name.clone(),
                    ty: ty.clone(),
                    address_taken: address_taken.contains(id),
                });
            }
            HirStmt::If {
                body,
                else_ifs,
                else_body,
                ..
            } => {
                collect_stmt_bindings(body, address_taken, locals);
                for (_, b) in else_ifs {
                    collect_stmt_bindings(b, address_taken, locals);
                }
                collect_stmt_bindings(else_body, address_taken, locals);
            }
            HirStmt::While { body, .. } => {
                collect_stmt_bindings(body, address_taken, locals);
            }
            HirStmt::ForRange {
                var,
                var_name,
                var_ty,
                body,
                ..
            } => {
                locals.push(HirLocal {
                    id: *var,
                    name: var_name.clone(),
                    ty: var_ty.clone(),
                    address_taken: address_taken.contains(var),
                });
                collect_stmt_bindings(body, address_taken, locals);
            }
            HirStmt::ForIn {
                index,
                index_name,
                elem,
                elem_name,
                elem_ty,
                elem_is_ref,
                body,
                ..
            } => {
                if let Some(id) = index {
                    locals.push(HirLocal {
                        id: *id,
                        name: index_name.clone(),
                        ty: HirType::Int,
                        address_taken: address_taken.contains(id),
                    });
                }
                if let Some(id) = elem {
                    let ty = if *elem_is_ref {
                        HirType::Ref(Box::new(elem_ty.clone()))
                    } else {
                        elem_ty.clone()
                    };
                    locals.push(HirLocal {
                        id: *id,
                        name: elem_name.clone(),
                        ty,
                        address_taken: address_taken.contains(id),
                    });
                }
                collect_stmt_bindings(body, address_taken, locals);
            }
            _ => {}
        }
    }
}

/// Expressions that denote a memory location, so they can be assigned to or
/// have a ref taken.
fn is_lvalue(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Ident(_) | ExprKind::FieldAccess { .. } | ExprKind::Index { .. }
    )
}

/// A value of type `actual` is accepted where `expected` is required when the
/// types match exactly or when `actual` is a ref that auto-derefs to `expected`.
fn type_matches(actual: &HirType, expected: &HirType) -> bool {
    actual == expected || deref_type(actual) == expected
}

fn check_returns(stmts: &[HirStmt], expected: &HirType, ctx: &mut TypeCheckCtx) {
    for stmt in stmts {
        match stmt {
            HirStmt::Return(Some(expr)) => {
                if *expected == HirType::Void {
                    ctx.error("void function cannot return a value".to_string());
                } else if !type_matches(&expr.ty, expected) {
                    ctx.error(format!("return: expected {}, got {}", expected, expr.ty));
                }
            }
            HirStmt::Return(None) if *expected != HirType::Void => {
                ctx.error(format!("return: expected {}, got void", expected));
            }
            HirStmt::If {
                body,
                else_ifs,
                else_body,
                ..
            } => {
                check_returns(body, expected, ctx);
                for (_, b) in else_ifs {
                    check_returns(b, expected, ctx);
                }
                check_returns(else_body, expected, ctx);
            }
            HirStmt::While { body, .. }
            | HirStmt::ForIn { body, .. }
            | HirStmt::ForRange { body, .. } => {
                check_returns(body, expected, ctx);
            }
            _ => {}
        }
    }
}

fn always_returns(stmts: &[HirStmt]) -> bool {
    for stmt in stmts {
        match stmt {
            HirStmt::Return(_) => return true,
            HirStmt::If {
                body,
                else_body,
                else_ifs,
                ..
            } => {
                if else_body.is_empty() {
                    continue;
                }
                let then_returns = always_returns(body);
                let else_returns = always_returns(else_body);
                let else_ifs_return = else_ifs.iter().all(|(_, b)| always_returns(b));
                if then_returns && else_returns && else_ifs_return {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Returns None when the literal does not fit the fixed range, so the caller
/// can report it instead of silently saturating.
fn parse_fixed(s: &str) -> Option<i16> {
    let val: f64 = s.parse().ok()?;
    let min = i16::MIN as f64 / FP_ONE as f64;
    let max = i16::MAX as f64 / FP_ONE as f64;
    if !val.is_finite() || val < min || val > max {
        return None;
    }
    Some((val * FP_ONE as f64).round() as i16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::parse;

    fn lower(src: &str) -> HirModule {
        let module = parse(src).unwrap();
        lower_to_hir(&module).unwrap()
    }

    fn lower_err(src: &str) -> Vec<CompileError> {
        let module = parse(src).unwrap();
        lower_to_hir(&module).unwrap_err()
    }

    fn global_init_value<'a>(hir: &'a HirModule, name: &str) -> &'a HirExpr {
        hir.global_init
            .iter()
            .find_map(|stmt| match stmt {
                HirStmt::Assign { target, value } => match &target.kind {
                    HirExprKind::Global(target_name) if target_name == name => Some(value),
                    _ => None,
                },
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing initializer for {name}"))
    }

    #[test]
    fn typed_decl_with_value() {
        let hir = lower("x: int = 5");
        assert_eq!(hir.globals.len(), 1);
        assert_eq!(hir.globals[0].name, "x");
        assert_eq!(hir.globals[0].ty, HirType::Int);
    }

    #[test]
    fn typed_decl_without_value() {
        let hir = lower("x: int");
        assert_eq!(hir.globals.len(), 1);
        assert_eq!(hir.globals[0].name, "x");
        assert_eq!(hir.globals[0].ty, HirType::Int);
    }

    #[test]
    fn global_initializers_keep_source_order() {
        let hir = lower("a: int\na = 5\nb = a");
        assert_eq!(hir.global_init.len(), 2);

        let HirStmt::Assign { target, value } = &hir.global_init[0] else {
            panic!("expected assignment");
        };
        assert!(matches!(&target.kind, HirExprKind::Global(name) if name == "a"));
        assert!(matches!(value.kind, HirExprKind::IntLit(5)));

        let HirStmt::Assign { target, value } = &hir.global_init[1] else {
            panic!("expected assignment");
        };
        assert!(matches!(&target.kind, HirExprKind::Global(name) if name == "b"));
        assert!(matches!(&value.kind, HirExprKind::Global(name) if name == "a"));
    }

    #[test]
    fn infer_int_from_literal() {
        let hir = lower("x = 5");
        assert_eq!(hir.globals[0].ty, HirType::Int);
    }

    #[test]
    fn infer_fixed_from_literal() {
        let hir = lower("y = 1.5");
        assert_eq!(hir.globals[0].ty, HirType::Fixed);
    }

    #[test]
    fn infer_str_from_literal() {
        let hir = lower("s = \"hi\"");
        assert_eq!(hir.globals[0].ty, HirType::Str);
    }

    #[test]
    fn type_mismatch_error() {
        let errs = lower_err("x: int = true");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("expected int, got bool")));
    }

    #[test]
    fn binop_type_check() {
        let hir = lower("x: int = 1 + 2");
        assert_eq!(hir.globals[0].ty, HirType::Int);
    }

    #[test]
    fn binop_mismatch() {
        let errs = lower_err("x: bool = true\ny: int = 1 + x");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("type mismatch: int vs bool")));
    }

    #[test]
    fn comparison_returns_bool() {
        let hir = lower("x: bool = 1 < 2");
        assert_eq!(hir.globals[0].ty, HirType::Bool);
    }

    #[test]
    fn struct_layout() {
        let hir = lower("struct Enemy\n  x: int\n  y: int\n  alive: bool\nend");
        assert_eq!(hir.structs.len(), 1);
        let s = &hir.structs[0];
        assert_eq!(s.size, 5);
        assert_eq!(s.fields[0].offset, 0);
        assert_eq!(s.fields[1].offset, 2);
        assert_eq!(s.fields[2].offset, 4);
    }

    #[test]
    fn field_access_type() {
        let hir = lower("struct Enemy\n  x: int\n  y: int\nend\ne: Enemy\ne.x = 10");
        // The assignment e.x = 10 should be in global_init
        assert!(!hir.global_init.is_empty());
    }

    #[test]
    fn intrinsic_recognition() {
        let hir = lower("cls(0)");
        match &hir.global_init[0] {
            HirStmt::Expression(expr) => match &expr.kind {
                HirExprKind::Intrinsic { op, .. } => assert_eq!(*op, Intrinsic::Cls),
                other => panic!("expected intrinsic, got {:?}", other),
            },
            other => panic!("expected expression, got {:?}", other),
        }
    }

    #[test]
    fn intrinsic_wrong_arg_count() {
        let errs = lower_err("cls(0, 1)");
        assert!(errs.iter().any(|e| e.message.contains("expected 1 args")));
    }

    #[test]
    fn save_load_return_bool() {
        let hir = lower("save()\nload()");
        for stmt in &hir.global_init {
            match stmt {
                HirStmt::Expression(expr) => {
                    assert_eq!(expr.ty, HirType::Bool);
                    assert!(matches!(expr.kind, HirExprKind::Intrinsic { .. }));
                }
                other => panic!("expected expression, got {:?}", other),
            }
        }
    }

    #[test]
    fn save_load_take_no_args() {
        let errs = lower_err("save(1)\nload(1)");
        assert_eq!(
            errs.iter()
                .filter(|e| e.message.contains("expected 0 args"))
                .count(),
            2
        );
    }

    #[test]
    fn function_call_return_type() {
        let hir = lower("fn add(a: int, b: int): int\n  return a + b\nend\nx: int = add(1, 2)");
        assert_eq!(hir.functions.len(), 1);
        assert_eq!(hir.globals[0].ty, HirType::Int);
    }

    #[test]
    fn string_pool_dedup() {
        let hir = lower("x = \"hello\"\ny = \"hello\"");
        assert_eq!(hir.string_pool, vec!["".to_string(), "hello".to_string()]);
    }

    #[test]
    fn fixed_point_conversion() {
        let hir = lower("x = 1.5");
        // The global should be of Fixed type
        assert_eq!(hir.globals[0].ty, HirType::Fixed);
    }

    #[test]
    fn undeclared_variable() {
        let errs = lower_err("fn f(): int\n  return x + 1\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("undeclared variable")));
    }

    #[test]
    fn return_type_mismatch() {
        let errs = lower_err("fn f(): int\n  return true\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("return: expected int, got bool")));
    }

    #[test]
    fn global_memory_addresses() {
        let hir = lower("x: int = 1\ny: int = 2");
        assert_eq!(hir.globals[0].address, 0);
        assert_eq!(hir.globals[1].address, 2);
    }

    #[test]
    fn array_type() {
        let hir = lower("a: array[10] of int");
        assert_eq!(
            hir.globals[0].ty,
            HirType::Array(Box::new(HirType::Int), 10)
        );
    }

    #[test]
    fn for_range_var_is_int() {
        // for-range in a function to test local var typing
        let hir = lower("fn f()\n  for i in 0..10\n    cls(i)\n  end\nend");
        assert_eq!(hir.functions.len(), 1);
    }

    #[test]
    fn for_range_bounds_auto_deref_ref_int() {
        let _hir =
            lower("fn f(lo: ref int, hi: ref int)\n  for i in lo..hi\n    cls(i)\n  end\nend");
    }

    #[test]
    fn for_in_types() {
        let hir = lower(
            "enemies: array[10] of int\nfn f()\n  for i, e in enemies\n    cls(e)\n  end\nend",
        );
        assert_eq!(hir.functions.len(), 1);
    }

    #[test]
    fn fixed_point_value() {
        assert_eq!(parse_fixed("1.5"), Some(FP_ONE + FP_ONE / 2));
        assert_eq!(parse_fixed("0.0"), Some(0));
        assert_eq!(parse_fixed("1.0"), Some(FP_ONE));
    }

    #[test]
    fn fixed_literal_at_range_edge() {
        assert_eq!(parse_fixed("127.99609375"), Some(i16::MAX));
        assert_eq!(parse_fixed("127.99609374999999"), Some(i16::MAX));
        // Values above the type range are rejected before rounding
        assert_eq!(parse_fixed("127.9961"), None);
        assert_eq!(parse_fixed("127.998"), None);
        assert_eq!(parse_fixed("128.0"), None);
    }

    #[test]
    fn fixed_min_max_constants() {
        let hir = lower("a = FIXED_MIN\nb = FIXED_MAX");
        assert_eq!(hir.globals[0].ty, HirType::Fixed);
        assert_eq!(hir.globals[1].ty, HirType::Fixed);
        assert!(matches!(
            global_init_value(&hir, "a").kind,
            HirExprKind::FixedLit(v) if v == i16::MIN
        ));
        assert!(matches!(
            global_init_value(&hir, "b").kind,
            HirExprKind::FixedLit(v) if v == i16::MAX
        ));
    }

    #[test]
    fn fixed_literal_out_of_range_error() {
        let errs = lower_err("fn f()\n  x = 300.0\nend");
        assert!(errs.iter().any(|e| e.message.contains("out of range")));
    }

    #[test]
    fn fixed_literal_above_max_errors_before_rounding() {
        let errs = lower_err("fn f()\n  x = 127.998\nend");
        assert!(errs.iter().any(|e| e.message.contains("out of range")));
    }

    #[test]
    fn negated_fixed_literal_out_of_range_error() {
        let errs = lower_err("fn f()\n  x = -300.0\nend");
        assert!(errs.iter().any(|e| e.message.contains("out of range")));
    }

    #[test]
    fn infer_local_from_assign() {
        let hir = lower("fn f(): int\n  y = 10\n  return y\nend");
        let f = &hir.functions[0];
        assert_eq!(f.locals.len(), 1);
        assert_eq!(f.locals[0].name, "y");
        assert_eq!(f.locals[0].ty, HirType::Int);
    }

    #[test]
    fn infer_local_used_in_if() {
        // The program from the bug report
        let hir = lower(
            "fn update(x: int): int\n  y = 10\n  if x > 0\n    y = y + x\n  else\n    y = y - x\n  end\n  return y\nend",
        );
        let f = &hir.functions[0];
        assert!(f
            .locals
            .iter()
            .any(|local| local.name == "y" && local.ty == HirType::Int));
    }

    #[test]
    fn void_fn_return_value_error() {
        let errs = lower_err("fn f()\n  return 1\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("void function cannot return a value")));
    }

    #[test]
    fn void_fn_return_value_nested_error() {
        let errs = lower_err("fn f(x: bool)\n  if x\n    return 1\n  end\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("void function cannot return a value")));
    }

    #[test]
    fn non_void_fn_bare_return_error() {
        let errs = lower_err("fn f(): int\n  return\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("return: expected int, got void")));
    }

    #[test]
    fn missing_return_on_else_path() {
        let errs = lower_err("fn f(x: int): int\n  if x > 100\n    return x\n  end\n  cls(0)\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("not all paths return")));
    }

    #[test]
    fn all_paths_return_ok() {
        let _hir =
            lower("fn f(x: int): int\n  if x > 0\n    return x\n  else\n    return 0\n  end\nend");
    }

    #[test]
    fn duplicate_function_name_error() {
        let errs = lower_err("fn f()\nend\nfn f(x: int)\nend");
        let err = errs
            .iter()
            .find(|e| e.message.contains("function 'f' is already defined"))
            .expect("duplicate function error");
        assert!(err.span.is_some());
    }

    // --- Ref semantics tests ---

    #[test]
    fn ref_scalar_param() {
        let hir = lower("fn f(x: ref int)\nend");
        assert_eq!(
            hir.functions[0].params[0].ty,
            HirType::Ref(Box::new(HirType::Int))
        );
    }

    #[test]
    fn ref_struct_param() {
        let hir = lower("struct V\n  x: int\nend\nfn f(v: ref V)\nend");
        assert_eq!(
            hir.functions[0].params[0].ty,
            HirType::Ref(Box::new(HirType::Struct("V".into())))
        );
    }

    #[test]
    fn ref_auto_deref_binop() {
        // ref int should auto-deref in arithmetic
        let _hir = lower("fn f(x: ref int): int\n  return x + 1\nend");
    }

    #[test]
    fn ref_auto_deref_comparison() {
        let _hir = lower("fn f(x: ref int): bool\n  return x > 0\nend");
    }

    #[test]
    fn ref_auto_deref_unary() {
        let _hir = lower("fn f(x: ref int): int\n  return -x\nend");
    }

    #[test]
    fn ref_auto_deref_call_arg() {
        // ref int auto-derefs when passed to non-ref int param
        let _hir = lower("fn g(x: int)\nend\nfn f(x: ref int)\n  g(x)\nend");
    }

    #[test]
    fn ref_forwarding() {
        // forwarding a ref param to another ref param
        let _hir = lower("fn g(x: ref int)\nend\nfn f(x: ref int)\n  g(x)\nend");
    }

    #[test]
    fn ref_explicit_at_call_site() {
        // explicit ref required for non-ref args
        let _hir = lower("fn g(x: ref int)\nend\nfn f()\n  y = 5\n  g(ref y)\nend");
    }

    #[test]
    fn ref_missing_at_call_site_error() {
        let errs = lower_err("fn g(x: ref int)\nend\nfn f()\n  y = 5\n  g(y)\nend");
        assert!(errs.iter().any(|e| e.message.contains("ref")));
    }

    #[test]
    fn assign_to_literal_error() {
        for src in [
            "fn f()\n  5 = 3\nend",
            "fn f()\n  true = false\nend",
            "fn f()\n  1.5 = 2.5\nend",
        ] {
            let errs = lower_err(src);
            assert!(errs.iter().any(|e| e.message.contains("lvalue")), "{src}");
        }
    }

    #[test]
    fn assign_to_constant_error() {
        for src in [
            "fn f()\n  INT_MAX = 5\nend",
            "fn f()\n  FIXED_MAX = 1.0\nend",
            "fn f()\n  PI = 1.0\nend",
        ] {
            let errs = lower_err(src);
            assert!(errs.iter().any(|e| e.message.contains("lvalue")), "{src}");
        }
    }

    #[test]
    fn assign_to_call_error() {
        let errs = lower_err("fn g(): int\n  return 1\nend\nfn f()\n  g() = 5\nend");
        assert!(errs.iter().any(|e| e.message.contains("lvalue")));
    }

    #[test]
    fn ref_non_lvalue_error() {
        let errs = lower_err("fn g(x: ref int)\nend\nfn f()\n  g(ref 5)\nend");
        assert!(errs.iter().any(|e| e.message.contains("lvalue")));
    }

    #[test]
    fn ref_in_struct_field_error() {
        let errs = lower_err("struct S\n  x: ref int\nend");
        assert!(errs.iter().any(|e| e.message.contains("cannot be ref")));
    }

    #[test]
    fn ref_in_array_element_error() {
        for src in [
            "a: array[4] of ref int",
            "struct S\n  a: array[4] of ref int\nend",
            "fn f(a: array[4] of ref int)\nend",
            "fn f()\n  a: array[4] of ref int\nend",
        ] {
            let errs = lower_err(src);
            assert!(
                errs.iter()
                    .any(|e| e.message.contains("array element type cannot be ref")),
                "{src}"
            );
        }
    }

    #[test]
    fn ref_return_type_error() {
        let errs = lower_err("fn f(x: ref int): ref int\n  return x\nend");
        assert!(errs.iter().any(|e| e.message.contains("cannot return ref")));
    }

    #[test]
    fn ref_nested_error() {
        let errs = lower_err("fn f(x: ref ref int)\nend");
        assert!(errs.iter().any(|e| e.message.contains("nested ref")));
    }

    #[test]
    fn ref_global_error() {
        let errs = lower_err("x: ref int");
        assert!(errs.iter().any(|e| e.message.contains("global")));
    }

    #[test]
    fn ref_declaration_requires_initializer() {
        for src in [
            "fn f()\n  p: ref int\nend",
            "struct V\n  x: int\nend\nfn f()\n  p: ref V\nend",
            "fn f()\n  p: ref array[2] of int\nend",
        ] {
            let errs = lower_err(src);
            assert!(
                errs.iter().any(|e| e
                    .message
                    .contains("ref declaration requires an initializer")),
                "{src}"
            );
        }
    }

    #[test]
    fn ref_declaration_with_initializer() {
        let _hir = lower("fn f(x: int)\n  p: ref int = ref x\n  p = 1\nend");
        let _hir = lower("fn g(q: ref int)\n  p: ref int = q\n  p = 1\nend");
        let _hir = lower(
            "struct V\n  x: int\nend\nv: V\na: array[2] of int\nfn f()\n  p: ref int = ref v.x\n  q: ref int = ref a[0]\nend",
        );
    }

    #[test]
    fn ref_write_through_type_check() {
        // x = 5 where x: ref int is write-through (OK)
        let _hir = lower("fn f(x: ref int)\n  x = 5\nend");
    }

    #[test]
    fn ref_rebind_type_check() {
        // x = ref y where x: ref int (OK, rebind)
        let _hir = lower("fn f(x: ref int)\n  y = 10\n  x = ref y\nend");
    }

    #[test]
    fn ref_field_access() {
        // Field access through ref struct
        let _hir = lower(
            "struct V\n  x: int\n  y: int\nend\nfn f(v: ref V): int\n  return v.x + v.y\nend",
        );
    }

    #[test]
    fn ref_field_assign() {
        // Field assignment through ref struct
        let _hir =
            lower("struct V\n  x: int\n  y: int\nend\nfn f(v: ref V)\n  v.x = 10\n  v.y = 20\nend");
    }

    #[test]
    fn ref_local_binding() {
        // p = ref game.player style binding
        let _hir = lower("struct V\n  x: int\nend\nv: V\nfn f()\n  p = ref v\n  p.x = 10\nend");
    }

    #[test]
    fn ref_scalar_is_address_taken() {
        // Taking ref of a local scalar marks it address-taken
        let hir = lower("fn f()\n  x = 5\n  g(ref x)\nend\nfn g(p: ref int)\nend");
        let x = hir.functions[0]
            .locals
            .iter()
            .find(|local| local.name == "x")
            .unwrap();
        assert!(x.address_taken);
    }

    #[test]
    fn ref_auto_deref_index() {
        // ref int used as index auto-derefs
        let _hir = lower("a: array[10] of int\nfn f(i: ref int)\n  cls(a[i])\nend");
    }

    #[test]
    fn ref_auto_deref_intrinsic_arg() {
        // ref int auto-derefs when passed to an int intrinsic param
        let _hir = lower("fn f(x: ref int)\n  cls(x)\nend");
    }

    #[test]
    fn ref_auto_deref_intrinsic_bool_arg() {
        let _hir = lower("fn f(b: ref bool)\n  spr(0, 0, 0, b, false)\nend");
    }

    #[test]
    fn ref_auto_deref_intrinsic_fixed_arg() {
        let _hir = lower("fn f(v: ref fixed)\n  tracef(v)\nend");
    }

    #[test]
    fn intrinsic_ref_compound_arg_error() {
        // Auto-deref only reaches the pointee type, so a struct still mismatches
        let errs = lower_err("struct V\n  x: int\nend\nfn f(v: ref V)\n  cls(v)\nend");
        assert!(errs.iter().any(|e| e.message.contains("cls arg 1")));
    }

    #[test]
    fn ref_auto_deref_if_cond() {
        let _hir = lower("fn f(b: ref bool)\n  if b\n  end\nend");
    }

    #[test]
    fn ref_auto_deref_else_if_cond() {
        let _hir = lower("fn f(b: ref bool)\n  if false\n  else if b\n  end\nend");
    }

    #[test]
    fn ref_auto_deref_while_cond() {
        let _hir = lower("fn f(b: ref bool)\n  while b\n  end\nend");
    }

    #[test]
    fn ref_auto_deref_for_in_iter() {
        // ref array iterates like the array it points to
        let _hir = lower(
            "struct C\n  x: int\nend\nfn f(a: ref array[4] of C)\n  for _, c in a\n    cls(c.x)\n  end\nend",
        );
    }

    #[test]
    fn ref_auto_deref_for_in_scalar_iter() {
        let _hir = lower("fn f(a: ref array[4] of int)\n  for _, v in a\n    cls(v)\n  end\nend");
    }

    #[test]
    fn for_in_struct_ref_element_forwards_to_ref_param() {
        // `ref e` makes the element type ref En; passes through to a ref param.
        let _hir = lower(
            "struct En\n  x: int\nend\nes: array[4] of En\nfn upd(e: ref En)\nend\nfn f()\n  for _, ref e in es\n    upd(e)\n  end\nend",
        );
    }

    #[test]
    fn for_in_struct_value_element_pass_to_value_param() {
        // Without `ref`, the element is a per-iter copy and matches a value param.
        let _hir = lower(
            "struct En\n  x: int\nend\nes: array[4] of En\nfn upd(e: En)\nend\nfn f()\n  for _, e in es\n    upd(e)\n  end\nend",
        );
    }

    #[test]
    fn for_in_struct_value_element_explicit_ref_at_call_site() {
        // `ref e` at the call site is also accepted: takes the address of the per-iter copy.
        let _hir = lower(
            "struct En\n  x: int\nend\nes: array[4] of En\nfn upd(e: ref En)\nend\nfn f()\n  for _, e in es\n    upd(ref e)\n  end\nend",
        );
    }

    #[test]
    fn for_in_scalar_value_element() {
        // Scalar value element can be passed to int params without ref.
        let _hir = lower(
            "xs: array[4] of int\nfn upd(v: int)\nend\nfn f()\n  for _, v in xs\n    upd(v)\n  end\nend",
        );
    }

    #[test]
    fn for_in_scalar_ref_element_writes_through() {
        // `ref v` makes the scalar element a ref int; writes go back to the array.
        let _hir =
            lower("xs: array[4] of int\nfn f()\n  for _, ref v in xs\n    v = v + 1\n  end\nend");
    }

    #[test]
    fn same_scope_local_redeclaration_error() {
        let errs = lower_err("fn f()\n  x: int = 1\n  x: int = 2\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("redeclaration of 'x' in the same scope")));
    }

    #[test]
    fn same_scope_inferred_then_annotated_error() {
        let errs = lower_err("fn f()\n  x = 1\n  x: int = 2\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("redeclaration of 'x' in the same scope")));
    }

    #[test]
    fn duplicate_parameter_error() {
        let errs = lower_err("fn f(x: int, x: int)\nend");
        let err = errs
            .iter()
            .find(|e| e.message.contains("redeclaration of 'x'"))
            .expect("duplicate parameter error");
        assert!(err.span.is_some());
    }

    #[test]
    fn duplicate_for_in_binding_error() {
        let errs = lower_err("a: array[2] of int\nfn f()\n  for i, i in a\n  end\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("redeclaration of 'i'")));
    }

    #[test]
    fn duplicate_global_error() {
        for src in [
            "x: int = 1\nx: int = 2",
            "x: int\nx: int",
            "x = 1\nx: int = 2",
        ] {
            let errs = lower_err(src);
            assert!(
                errs.iter()
                    .any(|e| e.message.contains("global 'x' is already declared")),
                "{src}"
            );
        }
    }

    #[test]
    fn nested_shadowing_is_allowed() {
        for src in [
            "fn f()\n  x = 1\n  if true\n    x: int = 2\n    cls(x)\n  end\nend",
            "fn f(x: int)\n  if true\n    x: int = 2\n    cls(x)\n  end\nend",
            "fn f()\n  for i in 0..3\n    i: int = 5\n    cls(i)\n  end\nend",
            "a: array[2] of int\nfn f()\n  for i, e in a\n    i: int = 5\n    e: int = 6\n    cls(i + e)\n  end\nend",
            "if true\n  x: int = 1\nend\nif true\n  x: int = 2\nend\nfn main()\nend",
            "fn f()\n  x = 1\n  if true\n    x = 2\n  end\nend",
            "g = 1\nfn f()\n  g: int = 2\nend",
        ] {
            let _ = lower(src);
        }
    }

    #[test]
    fn parameter_redeclaration_at_function_scope_error() {
        let errs = lower_err("fn f(x: int)\n  x: int = 2\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("redeclaration of 'x'")));
    }

    #[test]
    fn shadowing_declarations_have_distinct_ids() {
        let hir = lower("fn f()\n  x = 1\n  if true\n    x: int = 2\n    cls(x)\n  end\nend");
        let f = &hir.functions[0];
        let xs: Vec<_> = f.locals.iter().filter(|local| local.name == "x").collect();
        assert_eq!(xs.len(), 2);
        assert_ne!(xs[0].id, xs[1].id);
    }

    #[test]
    fn address_taken_is_per_binding() {
        let hir = lower(
            "fn set(p: ref int)\nend\nfn f()\n  x = 1\n  if true\n    x: int = 2\n    set(ref x)\n  end\nend",
        );
        let f = hir.functions.iter().find(|f| f.name == "f").unwrap();
        let xs: Vec<_> = f.locals.iter().filter(|local| local.name == "x").collect();
        assert_eq!(xs.len(), 2);
        assert!(!xs[0].address_taken);
        assert!(xs[1].address_taken);
    }

    #[test]
    fn address_taken_param_and_loop_var() {
        let hir = lower(
            "fn set(p: ref int)\nend\nfn f(x: int)\n  set(ref x)\n  for i in 0..2\n    set(ref i)\n  end\nend",
        );
        let f = hir.functions.iter().find(|f| f.name == "f").unwrap();
        let x = f.locals.iter().find(|local| local.name == "x").unwrap();
        let i = f.locals.iter().find(|local| local.name == "i").unwrap();
        assert!(x.address_taken);
        assert!(i.address_taken);
    }

    #[test]
    fn main_includes_global_init_locals() {
        let hir = lower("if true\n  y: array[2] of int\nend\nfn main()\nend");
        let main = hir.functions.iter().find(|f| f.name == "main").unwrap();
        assert!(main
            .locals
            .iter()
            .any(|local| local.name == "y" && matches!(local.ty, HirType::Array(..))));
    }

    // --- uint tests ---

    #[test]
    fn uint_decl_and_inference() {
        let hir = lower("a: uint = 5u\nb = 40000u\nc: uint\nd = 30000u + 10000u");
        assert_eq!(hir.globals[0].ty, HirType::Uint);
        assert_eq!(hir.globals[1].ty, HirType::Uint);
        assert_eq!(hir.globals[2].ty, HirType::Uint);
        assert_eq!(hir.globals[3].ty, HirType::Uint);
    }

    #[test]
    fn unsuffixed_literal_is_int_only() {
        let errs = lower_err("x = 40000");
        assert!(errs.iter().any(|e| e.message.contains("out of range")));

        let errs = lower_err("x: uint = 5");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("expected uint, got int")));
    }

    #[test]
    fn peek_and_poke_require_uint_addresses() {
        let _hir = lower("fn main()\n  poke(0x4A00u, 1)\n  tracei(peek(0xFFFFu))\nend");

        let errs = lower_err("fn main()\n  poke(0x4A00, 1)\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("poke arg 1: expected uint, got int")));

        let errs = lower_err("fn main()\n  tracei(peek(1))\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("peek arg 1: expected uint, got int")));
    }

    #[test]
    fn uint_literal_out_of_range() {
        let errs = lower_err("x: uint = 65536u");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("uint literal out of range")));
    }

    #[test]
    fn uint_arithmetic_requires_matching_types() {
        let _hir = lower("fn f(a: uint, b: uint): uint\n  return a + b\nend");
        let _hir = lower("fn f(a: uint): uint\n  return a + 1u\nend");
        let _hir = lower("fn f(a: uint): uint\n  return a >> 1u\nend");
        let _hir = lower("fn f(a: uint): bool\n  return a < 5u\nend");

        let errs = lower_err("fn f(a: uint): uint\n  return a + 1\nend");
        assert!(errs.iter().any(|e| e.message.contains("type mismatch")));

        let errs = lower_err("fn f(a: uint, b: int): uint\n  return a + b\nend");
        assert!(errs.iter().any(|e| e.message.contains("type mismatch")));

        let errs = lower_err("x: uint = 30000 + 10000");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("expected uint, got int")));
    }

    #[test]
    fn uint_unary_operators() {
        let _hir = lower("fn f(a: uint): uint\n  return ~a\nend");
        let errs = lower_err("fn f(a: uint): uint\n  return -a\nend");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("cannot negate uint")));

        let errs = lower_err("x = -1u");
        assert!(errs
            .iter()
            .any(|e| e.message.contains("cannot negate uint")));
    }

    #[test]
    fn uint_constants_are_typed() {
        let hir = lower("a = UINT_MIN\nb = UINT_MAX");
        assert_eq!(hir.globals[0].ty, HirType::Uint);
        assert_eq!(hir.globals[1].ty, HirType::Uint);
        assert!(matches!(
            global_init_value(&hir, "a").kind,
            HirExprKind::UintLit(0)
        ));
        assert!(matches!(
            global_init_value(&hir, "b").kind,
            HirExprKind::UintLit(65535)
        ));
    }

    #[test]
    fn uint_conversion_intrinsics() {
        let _hir = lower("fn f(a: int): uint\n  return itou(a)\nend");
        let _hir = lower("fn f(a: uint): int\n  return utoi(a)\nend");
        let _hir = lower("fn f(a: fixed): uint\n  return ftou(a)\nend");
        let _hir = lower("fn f(a: uint): fixed\n  return utof(a)\nend");

        let errs = lower_err("fn f(a: int): uint\n  return ftou(a)\nend");
        assert!(errs.iter().any(|e| e.message.contains("ftou arg 1")));
        let errs = lower_err("fn f(a: int): fixed\n  return utof(a)\nend");
        assert!(errs.iter().any(|e| e.message.contains("utof arg 1")));
    }

    #[test]
    fn uint_print_trace_and_minmax() {
        let _hir = lower("printu(5u, 0, 0, 1)\ntraceu(5u)");
        let _hir = lower("fn f(a: uint, b: uint): uint\n  return minu(a, b)\nend");
        let _hir = lower("fn f(a: uint, b: uint): uint\n  return maxu(a, b)\nend");

        let errs = lower_err("printu(5, 0, 0, 1)");
        assert!(errs.iter().any(|e| e.message.contains("printu arg 1")));
        let errs = lower_err("fn f(a: uint): uint\n  return minu(a, 1)\nend");
        assert!(errs.iter().any(|e| e.message.contains("minu arg 2")));
    }

    #[test]
    fn uint_struct_and_array_layout() {
        let hir = lower("struct S\n  addr: uint\n  live: bool\nend");
        let s = &hir.structs[0];
        assert_eq!(s.size, 3);
        assert_eq!(s.fields[0].ty, HirType::Uint);
        assert_eq!(s.fields[0].offset, 0);
        assert_eq!(s.fields[1].offset, 2);

        let hir = lower("a: array[2] of uint");
        assert_eq!(
            hir.globals[0].ty,
            HirType::Array(Box::new(HirType::Uint), 2)
        );

        let hir = lower("x: uint = 1u\ny: uint = 2u");
        assert_eq!(hir.globals[0].address, 0);
        assert_eq!(hir.globals[1].address, 2);
    }

    #[test]
    fn uint_for_in_element() {
        let _hir = lower("a: array[2] of uint\nfn f()\n  for _, v in a\n    traceu(v)\n  end\nend");
    }

    #[test]
    fn uint_ref_types() {
        let hir = lower("fn f(a: ref uint): uint\n  return a\nend");
        assert_eq!(
            hir.functions[0].params[0].ty,
            HirType::Ref(Box::new(HirType::Uint))
        );
    }

    #[test]
    fn uint_range_loop_type() {
        let hir = lower("fn f()\n  for i in 0u..10u\n    cls(0)\n  end\nend");
        let i = hir.functions[0]
            .locals
            .iter()
            .find(|local| local.name == "i")
            .unwrap();
        assert_eq!(i.ty, HirType::Uint);

        let hir = lower("fn f()\n  for i in 0..10\n    cls(0)\n  end\nend");
        let i = hir.functions[0]
            .locals
            .iter()
            .find(|local| local.name == "i")
            .unwrap();
        assert_eq!(i.ty, HirType::Int);

        let errs = lower_err("fn f()\n  for i in 0..10u\n    cls(0)\n  end\nend");
        assert!(errs.iter().any(|e| e.message.contains("same type")));
    }

    #[test]
    fn uint_array_index_requires_conversion() {
        let errs = lower_err("a: array[2] of int\nfn f(i: uint)\n  cls(a[i])\nend");
        assert!(errs.iter().any(|e| e.message.contains("index must be int")));
    }

    #[test]
    fn rndu_requires_uint() {
        let _hir = lower("fn f(n: uint): uint\n  return rndu(n)\nend");
        let hir = lower("x = rndu(10u)");
        assert_eq!(hir.globals[0].ty, HirType::Uint);

        let errs = lower_err("x = rndu(10)");
        assert!(errs.iter().any(|e| e.message.contains("rndu arg 1")));

        let errs = lower_err("x = rndu()");
        assert!(errs.iter().any(|e| e.message.contains("expected 1 args")));
    }
}
