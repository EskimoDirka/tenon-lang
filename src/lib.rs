//! Tenon milestone 5. The trusted parts are listed in DECISIONS.md.
pub mod algebra;
pub mod bits;
pub mod cabi;
pub mod calls;
pub mod challenge;
pub mod check;
pub mod contract;
pub mod encode;
pub mod decode;
pub mod edit;
pub mod flow;
pub mod help;
pub mod interp;
pub mod json;
pub mod keys;
pub mod known;
pub mod log;
pub mod long;
pub mod model;
pub mod mutate;
pub mod native;
pub mod secret;
pub mod serve;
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
