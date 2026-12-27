//! What a target does not allow is rejected with the error of a native literal, and only
//! the schema of a struct constructs it. Each `--cfg` switches on one faulty construction.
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
        hidden: u8,
    }
}

/// One macro generates these structs here and in the fixture, so they read the same.
mod generated {
    refield_test_facade_consumer::facade::generate!(u8);
}

fn main() {
    let raw = Raw { port: 1, hidden: 2 };
    #[cfg(private_field)]
    let _ = refield!(model::Target { ..raw });
    #[cfg(non_exhaustive)]
    let _ = refield!(refield_test_models::NonExhaustiveModel { ..raw });
    // The glob import brings the schema of the fixture, and the alias in front of it the
    // type of this crate.
    #[cfg(another_crate)]
    {
        use refield_test_facade_consumer::generated::*;
        type WithArgument = generated::WithArgument;
        let _ = refield!(WithArgument { value: 1 });
    }
    // The same if the caller of the macro passes no token of the struct.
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
