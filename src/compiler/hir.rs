use crate::compiler::ast::{BinOp, UnaryOp};

#[derive(Debug, Clone, PartialEq)]
pub enum HirType {
    Int,
    Uint,
    Fixed,
    Bool,
    Str,
    Void,
    Ref(Box<HirType>),
    Array(Box<HirType>, i16),
    Struct(String),
}

impl std::fmt::Display for HirType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Int => write!(f, "int"),
            Self::Uint => write!(f, "uint"),
            Self::Fixed => write!(f, "fixed"),
            Self::Bool => write!(f, "bool"),
            Self::Str => write!(f, "str"),
            Self::Void => write!(f, "void"),
            Self::Ref(inner) => write!(f, "ref {inner}"),
            Self::Array(elem, size) => write!(f, "array[{size}] of {elem}"),
            Self::Struct(name) => write!(f, "{name}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Intrinsic {
    Pset,
    Pget,
    Cls,
    Line,
    Rect,
    Circ,
    Spr,
    Palt,
    Prints,
    Printi,
    Btn,
    Btnp,
    Sfx,
    Peek,
    Poke,
    Sin,
    Cos,
    Sqrt,
    Abs,
    Min,
    Max,
    Flip,
    Tracei,
    Traces,
    Time,
    Rnd,
    Rndu,
    Exp,
    Log,
    Pow,
    Atan2,
    Ftoi,
    Itof,
    Ftou,
    Utof,
    Itou,
    Utoi,
    Tracef,
    Printf,
    Printu,
    Traceu,
    Minu,
    Maxu,
    Mget,
    Mset,
    Map,
    Save,
    Load,
}

/// Identity of a local binding. Every declaration, parameter, and loop binding
/// gets its own id, so nested declarations that share a name remain distinct.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalId(pub u32);

#[derive(Debug, Clone, PartialEq)]
pub struct HirExpr {
    pub kind: HirExprKind,
    pub ty: HirType,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirExprKind {
    IntLit(i16),
    UintLit(u16),
    FixedLit(i16),
    BoolLit(bool),
    StrLit(u16),
    Var(LocalId),
    Global(String),
    BinOp {
        op: BinOp,
        lhs: Box<HirExpr>,
        rhs: Box<HirExpr>,
    },
    UnaryOp {
        op: UnaryOp,
        expr: Box<HirExpr>,
    },
    Call {
        name: String,
        args: Vec<HirExpr>,
    },
    Intrinsic {
        op: Intrinsic,
        args: Vec<HirExpr>,
    },
    Index {
        expr: Box<HirExpr>,
        index: Box<HirExpr>,
    },
    FieldAccess {
        expr: Box<HirExpr>,
        field: String,
        offset: u16,
    },
    AddrOf(Box<HirExpr>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirStmt {
    VarDecl {
        id: LocalId,
        name: String,
        ty: HirType,
        value: Option<HirExpr>,
    },
    Assign {
        target: HirExpr,
        value: HirExpr,
    },
    If {
        cond: HirExpr,
        body: Vec<HirStmt>,
        else_ifs: Vec<(HirExpr, Vec<HirStmt>)>,
        else_body: Vec<HirStmt>,
    },
    While {
        cond: HirExpr,
        body: Vec<HirStmt>,
    },
    ForIn {
        index: Option<LocalId>,
        index_name: String,
        elem: Option<LocalId>,
        elem_name: String,
        elem_ty: HirType,
        elem_is_ref: bool,
        iter: HirExpr,
        body: Vec<HirStmt>,
    },
    ForRange {
        var: LocalId,
        var_name: String,
        var_ty: HirType,
        start: HirExpr,
        end: HirExpr,
        inclusive: bool,
        body: Vec<HirStmt>,
    },
    Return(Option<HirExpr>),
    Expression(HirExpr),
    Break,
    Continue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirStruct {
    pub name: String,
    pub fields: Vec<HirStructField>,
    pub size: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirStructField {
    pub name: String,
    pub ty: HirType,
    pub offset: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirGlobal {
    pub name: String,
    pub ty: HirType,
    pub address: u16,
    pub init: Option<HirExpr>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirFunc {
    pub name: String,
    pub params: Vec<HirParam>,
    pub ret_type: HirType,
    /// Every local binding in the function, including parameters and loop
    /// bindings. For main, this also includes locals from global_init because
    /// that code is lowered into main's prologue.
    pub locals: Vec<HirLocal>,
    pub body: Vec<HirStmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirParam {
    pub id: LocalId,
    pub name: String,
    pub ty: HirType,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirLocal {
    pub id: LocalId,
    pub name: String,
    pub ty: HirType,
    /// True when the source took this local's address with `ref`. Scalars with
    /// this flag need a frame slot. Compound locals already have one.
    pub address_taken: bool,
}

#[derive(Debug)]
pub struct HirModule {
    pub structs: Vec<HirStruct>,
    pub globals: Vec<HirGlobal>,
    pub functions: Vec<HirFunc>,
    pub global_init: Vec<HirStmt>,
    pub string_pool: Vec<String>,
}

pub fn type_size(ty: &HirType, structs: &[HirStruct]) -> u16 {
    match ty {
        HirType::Int | HirType::Uint | HirType::Fixed | HirType::Str | HirType::Ref(_) => 2,
        HirType::Bool => 1,
        HirType::Void => 0,
        HirType::Array(elem, count) => type_size(elem, structs) * (*count as u16),
        HirType::Struct(name) => structs
            .iter()
            .find(|s| s.name == *name)
            .map(|s| s.size)
            .unwrap_or(0),
    }
}

/// Reads a `ref T` as a `T`. Non-ref types are returned unchanged.
pub fn deref_type(ty: &HirType) -> &HirType {
    match ty {
        HirType::Ref(inner) => inner.as_ref(),
        other => other,
    }
}
