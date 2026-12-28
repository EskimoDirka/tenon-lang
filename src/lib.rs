//! Tenon milestone 1. The trusted parts are listed in DECISIONS.md.
pub mod check;
pub mod contract;
pub mod encode;
pub mod flow;
pub mod interp;
pub mod json;
pub mod model;
pub mod native;
pub mod solve;
pub mod symex;
pub mod syntax;
pub mod term;

/// One finding. `code` is stable; see SPEC.md section 11.
#[derive(Clone, Debug, PartialEq)]
pub struct Diag {
    pub code: &'static str,
    pub line: usize,
    pub msg: String,
}

impl Diag {
    pub fn new(code: &'static str, line: usize, msg: impl Into<String>) -> Diag {
        Diag { code, line, msg: msg.into() }
    }
}
