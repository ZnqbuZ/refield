//! A re-export facade for `refield`.
//!
//! Downstream fixtures depend on this crate only, so the `refield` crate is
//! not a direct dependency of theirs and `proc-macro-crate` cannot name it
//! while expanding the call site.

pub use refield::*;

#[doc(hidden)]
pub mod support {
    /// The default of a struct in the consumer fixture.
    pub fn fallback() -> u8 {
        4
    }
}
