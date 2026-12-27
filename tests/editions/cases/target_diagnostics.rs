//! What a target does not allow is rejected with the error of a native literal. Each
//! `--cfg` switches on one faulty construction.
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

fn main() {
    let raw = Raw { port: 1, hidden: 2 };
    #[cfg(private_field)]
    let _ = refield!(model::Target { ..raw });
    #[cfg(non_exhaustive)]
    let _ = refield!(refield_test_models::NonExhaustiveModel { ..raw });
    assert_eq!(raw.port, 1);
    println!("target_diagnostics ok");
}
