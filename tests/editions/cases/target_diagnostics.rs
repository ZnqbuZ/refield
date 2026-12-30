//! What a struct literal cannot do, `refield!` cannot do either, and it reports the same error.
//! The schema of another struct is an error as well. Each `--cfg` enables one such
//! construction.
#![allow(dead_code)]
use refield::refield;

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
