//! What a struct literal cannot do, `refield!` cannot do either, and it reports the same error.
//! The schema of another struct is an error as well. Each `--cfg` enables one such
//! construction.
#![allow(dead_code)]
use refield::{refield, refieldable};

struct Raw {
    port: u16,
    hidden: u8,
}

mod model {
    #[derive(refield::Refield)]
    pub struct Target {
        pub port: u16,
        #[refield(default = 1)]
        hidden: u8,
    }
}

#[derive(refield::Refield)]
struct Generic<T> {
    #[refield(default(where T: Default || T::default()))]
    value: T,
}

/// The macro generates the same structs in this crate and in the fixture, so the tokens of both
/// are the same.
mod generated {
    refield_test_facade_consumer::facade::generate!(u8);
}

fn main() {
    let raw = Raw { port: 1, hidden: 2 };
    #[cfg(private_field)]
    let _ = refield!(model::Target { ..raw });
    #[cfg(private_default)]
    let _ = refield!(model::Target { port: 1 });
    #[cfg(non_exhaustive)]
    let _ = refield!(refield_test_models::NonExhaustiveModel { ..raw });
    // The type after `as` is another struct, or has other generic arguments. The error is at the
    // construction, and not at the definition of the struct.
    #[cfg(another_struct)]
    let _ = refield!(model::Target as Generic { ..raw });
    #[cfg(other_arguments)]
    let _ = refield!(Generic<u8> as Generic<u16> { value: 1 });
    // The default needs a bound that `&Raw` does not satisfy.
    #[cfg(no_bound)]
    let _ = refield!(Generic<&Raw> {});
    // The name `WithArgument` is an alias of the struct in this crate, but the companion macro
    // with this name comes from the glob import, so it belongs to the struct in the fixture.
    #[cfg(another_crate)]
    {
        use refield_test_facade_consumer::generated::*;
        type WithArgument = generated::WithArgument;
        let _ = refield!(WithArgument { value: 1 });
    }
    // The same with a struct that contains no token of the code that calls `generate!`.
    #[cfg(another_crate_without_tokens)]
    {
        use refield_test_facade_consumer::generated::*;
        type WithoutArgument = generated::WithoutArgument;
        let _ = refield!(WithoutArgument { value: 1 });
    }
    assert_eq!(raw.port, 1);
    assert_eq!(refield!(generated::WithArgument { value: 1 }).value, 1);
    assert_eq!(refield!(generated::WithoutArgument { value: 1 }).value, 1);
    println!("target_diagnostics ok");
}

/// The block does not define a struct for these names: the compiler removes `Disabled`, and `Item`
/// is a tuple.
#[refieldable]
impl Iterator for Raw {
    #[cfg(any())]
    type Disabled = Generic<u8>;
    type Item = (u16, u8);

    fn next(&mut self) -> Option<Self::Item> {
        #[cfg(no_struct)]
        let _ = refield!(Self::Disabled { value: 1 });
        #[cfg(no_struct)]
        let _ = refield!(<Self as Iterator>::Item { value: 1 });
        None
    }
}

trait Build {
    type Own<T>;
    fn build() -> u16;
}

trait Other {
    type Own<T>;
}

impl Other for Raw {
    type Own<T> = model::Target;
}

#[refieldable]
impl Build for Raw {
    type Own<T> = Generic<T>;

    fn build() -> u16 {
        // The argument is the one that is written, and not the one that fits the value.
        #[cfg(other_value)]
        let _ = refield!(Generic as Self::Own<u16> { value: 1u8 });
        // This is the `Own` of another trait. It has to be the same struct as well, although the
        // type in front of `as` says which one is meant.
        #[cfg(another_trait)]
        let _ = refield!(Generic as <Self as Other>::Own { value: 1 });
        refield!(Self::Own<u16> { value: 1 }).value
    }
}

/// The compiler advises to call a function that returns the struct instead. This must not be a
/// generated method.
#[cfg(no_constructor)]
fn no_constructor() -> Generic<u8> {
    Generic::new()
}

/// The alias has the schema of a struct that it does not stand for. The error is at the
/// construction, and the compiler also shows the struct that the schema belongs to.
#[cfg(wrong_alias)]
fn wrong_alias() {
    #[refieldable(as = Generic)]
    type Alias = model::Target;
    let _ = refield!(Alias { value: 1 });
}
