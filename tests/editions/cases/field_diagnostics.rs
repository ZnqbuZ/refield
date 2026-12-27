//! Errors in written fields are reported at the written tokens, as in a
//! native literal. Each `--cfg` switches on one faulty construction.
#![allow(dead_code)]
use refield::{Refield, refield};

#[derive(Clone, Copy)]
struct Raw {
    a: u8,
    b: u8,
}

#[derive(Refield)]
struct Target {
    a: u8,
    b: u8,
}

fn main() {
    let raw = Raw { a: 1, b: 2 };
    #[cfg(unknown)]
    let _ = refield!(Target { raw.., missing: 3 });
    #[cfg(duplicate)]
    let _ = refield!(Target { raw.., a: 3, a: 4 });
    #[cfg(wrong_type)]
    let _ = refield!(Target { raw.., a: "three" });
    // A malformed attribute on a written field is reported at its `cfg`,
    // twice, like every malformed attribute: once in the `Prepare` carrier,
    // and once in the final literal, where the entries keep the attributes
    // that they were written with.
    #[cfg(malformed)]
    let _ = refield!(Target {
        raw..,
        #[cfg(a, b)]
        a: 3,
    });
    // `_` takes a declared default, which `a` does not have.
    #[cfg(no_default)]
    let _ = refield!(Target { raw.., a: _ });
    let target = refield!(Target { raw.., a: 3 });
    assert_eq!((target.a, target.b), (3, 2));
    println!("field_diagnostics ok");
}
