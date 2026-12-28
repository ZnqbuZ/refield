//! A library that reexports the macros of `refield`, which it depends on under another name.
//!
//! A crate that only depends on this library uses `refield` without a path to it. This is what
//! the other fixtures check.

pub use renamed::*;

/// Structs for a crate that does not depend on `refield`.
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

/// Generates two structs. If two crates call this macro, the tokens of the structs are the same
/// in both. Only `WithArgument` contains a token of the code that calls the macro.
#[macro_export]
macro_rules! generate {
    ($Argument:ty) => {
        #[derive($crate::Refield, Debug, PartialEq, Eq)]
        pub struct WithArgument {
            pub value: $Argument,
        }

        #[derive($crate::Refield, Debug, PartialEq, Eq)]
        pub struct WithoutArgument {
            pub value: u8,
        }
    };
}

#[doc(hidden)]
pub mod support {
    /// Returns the default of a field in the fixture `facade-consumer`.
    pub fn fallback() -> u8 {
        4
    }
}
