#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use refield::{Refield, refieldable};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRecord {
    pub origin: Option<String>,
    pub ttl: u32,
    pub records: Vec<String>,
    pub extra_unused: u64,
}

#[derive(Refield, Debug, Clone, PartialEq, Eq)]
pub struct RootModel {
    pub origin: String,
    #[refield(default = 60)]
    pub ttl: u32,
    #[refield(default)]
    pub records: Vec<String>,
}

pub mod nested {
    use alloc::string::String;
    use refield::{Refield, refieldable};

    // This struct has the same name as the one above. Both companion macros are exported, which
    // puts them into the root of the crate, so they need different names there.
    #[derive(Refield, Debug, Clone, PartialEq, Eq)]
    pub struct RootModel {
        pub a: i32,
        pub b: String,
    }

    #[refieldable]
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct GenericModel<T, U> {
        pub first: T,
        pub second: U,
        #[refield(default = 99)]
        pub tag: u32,
    }

    #[derive(Refield, Debug, Clone, PartialEq, Eq)]
    pub struct TupleModel(pub i32, pub String);
}

mod private_inner {
    use refield::Refield;

    #[derive(Refield, Debug, Clone, PartialEq, Eq)]
    pub struct HiddenExport {
        pub x: i32,
        pub y: i32,
    }
}

pub use private_inner::HiddenExport;
pub use private_inner::HiddenExport as RenamedExport;

pub mod glob_source {
    use refield::Refield;

    #[derive(Refield, Debug, Clone, PartialEq, Eq)]
    pub struct GlobExport {
        pub left: i32,
        pub right: i32,
    }
}

pub mod glob_reexport {
    pub use crate::glob_source::*;
}

#[refieldable]
pub type SpecializedModel<T> = nested::GenericModel<T, String>;

#[refieldable]
pub type ChainedAlias = SpecializedModel<i64>;

// This function is private, but the default below uses it. A construction in another crate must
// be able to use this default.
fn default_retries() -> u8 {
    3
}

#[derive(Refield, Debug, Clone, PartialEq, Eq)]
pub struct CrossCrateModel<T: Default> {
    pub host: String,
    #[refield(default = default_retries())]
    pub retries: u8,
    #[refield(default = T::default())]
    pub payload: T,
}

// An alias of a tuple struct. A construction in another crate can use its name.
#[refieldable]
pub type TupleModelAlias = nested::TupleModel;

/// The source for `build_prepared`, which has a field with an attribute. Here, this is done in
/// a crate with `#![no_std]`.
pub struct PreparedRaw {
    pub value: u8,
    pub other: u8,
}

#[derive(Refield, Debug, Clone, PartialEq, Eq)]
pub struct PreparedModel {
    pub value: u8,
    pub other: u8,
}

pub fn build_prepared(raw: PreparedRaw) -> PreparedModel {
    refield::refield!(PreparedModel {
        #[cfg(any())]
        value: missing_name,
        ..raw
    })
}

/// `gen` is a name like any other in this crate, but a keyword since Rust 2024.
#[derive(Refield, Debug, Clone, PartialEq, Eq)]
pub struct Generation {
    pub gen: u8,
}

pub fn build_generation(gen: u8) -> Generation {
    let raw = refield::refield!(Generation { gen });
    refield::refield!(Generation { ..raw })
}

/// Because of `#[non_exhaustive]`, only this crate can construct this struct, also with
/// `refield!`. The edition case `target_diagnostics` checks the error in another crate.
#[derive(Refield, Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct NonExhaustiveModel {
    pub port: u16,
}
