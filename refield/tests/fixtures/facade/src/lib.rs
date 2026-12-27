//! A re-export facade for `refield`, which has another name in this crate.
//!
//! Downstream fixtures depend on this crate only, so the `refield` crate is
//! not a direct dependency of theirs and nothing there can name it.

pub use renamed::*;

/// Structs that a crate without a dependency on `refield` constructs.
pub mod structs {
    use renamed::{Refield, refieldable};

    #[derive(Refield, Debug, PartialEq, Eq)]
    pub struct Target {
        pub value: u8,
        #[refield(default = 2)]
        pub other: u8,
    }

    #[refieldable]
    pub type Alias = Target;
}

/// Generates structs that read the same in every crate. The caller passes a
/// type for one of them, and nothing for the other.
#[macro_export]
macro_rules! generate {
    ($argument:ty) => {
        #[derive($crate::Refield, Debug, PartialEq, Eq)]
        pub struct WithArgument {
            pub value: $argument,
        }

        #[derive($crate::Refield, Debug, PartialEq, Eq)]
        pub struct WithoutArgument {
            pub value: u8,
        }
    };
}

#[doc(hidden)]
pub mod support {
    /// The default of a struct in the consumer fixture.
    pub fn fallback() -> u8 {
        4
    }
}
