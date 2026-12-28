//! Uses `refield` only through the reexport in `facade`.
//!
//! This crate does not depend on `refield`, so the path `::refield` does not exist here. The
//! generated code must not contain it.

pub use facade;
use facade::{Refield, refield};

/// The same structs as in every other crate that calls `facade::generate!`.
pub mod generated {
    facade::generate!(u8);
}

pub struct Raw {
    pub value: u8,
}

#[derive(Refield, Debug, PartialEq, Eq)]
pub struct Target {
    pub value: u8,
}

pub fn build(raw: Raw) -> Target {
    refield!(Target { ..raw })
}

#[derive(Refield, Debug, PartialEq, Eq)]
pub struct DefaultTarget {
    #[refield(default = facade::support::fallback())]
    pub value: u8,
}

pub fn build_default() -> DefaultTarget {
    refield!(DefaultTarget {})
}

// For a field with an attribute, the generated code also uses `Prepare` and `discard`.
pub fn build_with_attribute(raw: Raw) -> Target {
    refield!(Target {
        #[cfg(any())]
        value: missing_name,
        ..raw
    })
}

/// Items with `#[refieldable]` inside of each other. The generated code of each defines macros
/// with the same names.
pub mod nested {
    use facade::{refield, refieldable};

    pub struct Raw {
        pub first: u8,
        pub second: u8,
    }

    #[refieldable]
    #[derive(Debug, PartialEq, Eq)]
    pub struct Outer {
        pub first: u8,
        pub second: u8,
    }

    #[refieldable]
    impl Outer {
        pub fn new(raw: Raw) -> Self {
            #[refieldable]
            struct Inner {
                first: u8,
                #[refield(default = 7)]
                second: u8,
            }

            #[refieldable]
            impl Inner {
                fn new() -> Self {
                    refield!(Self {
                        #[cfg(all())]
                        first: refield!(Outer {
                            #[cfg(all())]
                            first: 5,
                            second: 1,
                        })
                        .first,
                        second: _,
                    })
                }
            }

            let inner = Inner::new();
            refield!(Self {
                raw..,
                #[cfg(all())]
                first: inner.first + inner.second,
            })
        }
    }
}

/// Constructs structs from other crates.
pub mod foreign {
    use facade::structs::{Alias, Target};
    use facade::{refield, refieldable};
    use models::PreparedModel as Direct;

    struct Raw {
        value: u8,
        other: u8,
    }

    fn raw() -> Raw {
        Raw { value: 1, other: 2 }
    }

    #[refieldable]
    type Local = Alias;

    trait Build {
        fn build() -> Self;
    }

    #[refieldable]
    impl Build for Target {
        fn build() -> Self {
            refield!(Self { ..raw() })
        }
    }

    macro_rules! build {
        ($Target:ident) => {
            [
                refield!($Target { ..raw() }),
                refield!($Target {
                    raw()..,
                    #[cfg(any())]
                    value: missing_name,
                }),
            ]
        };
    }

    pub fn direct() -> [Direct; 2] {
        build!(Direct)
    }

    pub fn facade() -> [Target; 10] {
        let [first, second] = build!(Target);
        let [third, fourth] = build!(Alias);
        let [fifth, sixth] = build!(Local);
        let seventh = Target! { ..raw() };
        let eighth = Target! { value: 1, other: _ };
        [
            first,
            second,
            third,
            fourth,
            fifth,
            sixth,
            seventh,
            eighth,
            Local! { value: 1 },
            Build::build(),
        ]
    }
}
