//! Errors in reading the source are reported at the source the user wrote,
//! with the target field if the types differ, and lints in user-written code
//! are not silenced by the expansion. Each `--cfg` switches on one faulty case.
#![allow(dead_code)]
use refield::{Refield, refield};

struct Raw {
    a: u8,
    b: String,
}

struct Partial {
    a: u8,
}

struct Wrong {
    a: String,
    b: String,
}

#[derive(Refield)]
struct Target {
    a: u8,
    b: String,
}

struct Small {
    a: u8,
}

#[deprecated]
static OLD: Small = Small { a: 1 };

#[derive(Refield)]
struct Legacy {
    #[deprecated]
    a: u8,
}

// The deprecated target field is filled under `#[allow(deprecated)]`; the
// deprecated static the user wrote is still reported.
#[cfg(deprecated_name)]
#[deny(deprecated)]
fn legacy() -> Legacy {
    refield!(Legacy { ..OLD })
}

// A default keeps the lints of the code the user wrote.
#[cfg(unused_in_default)]
#[deny(unused_variables)]
mod default {
    #[derive(refield::Refield)]
    struct Defaulted {
        #[refield(default = { let x = 1; 5 })]
        a: u8,
    }
}

// The helpers' generated names are not reported as user code.
#[deny(non_snake_case, dead_code, unused_variables)]
mod clean {
    #[derive(refield::Refield)]
    pub struct Helped {
        #[refield(default = 1)]
        pub a: u8,
        #[refield(default = 7)]
        pub c: u8,
    }
}

fn main() {
    let raw = Raw { a: 1, b: String::new() };
    #[cfg(missing)]
    let _ = refield!(Target { Partial { a: 1 }.. });
    #[cfg(mismatch)]
    let _ = refield!(Target { Wrong { a: String::new(), b: String::new() }.. });
    #[cfg(behind)]
    let _ = {
        let borrowed = &raw;
        refield!(Target { ..*borrowed })
    };
    #[cfg(primitive)]
    let _ = refield!(Target { 5u8.. });
    let small = Small { a: 1 };
    let helped = refield!(clean::Helped { c: _, ..small });
    assert_eq!((helped.a, helped.c), (1, 7));
    let target = refield!(Target { ..raw });
    assert_eq!((target.a, target.b.len()), (1, 0));
    println!("source diagnostics ok");
}

struct Borrowed<'a> {
    text: &'a str,
}

#[derive(Refield)]
struct Eternal {
    text: &'static str,
}

// A lifetime that is too short is reported where the source is written, without
// pointing at the target field's definition.
#[cfg(lifetime)]
fn outlive<'a>(raw: Borrowed<'a>) -> Eternal {
    refield!(Eternal { ..raw })
}

// An element that cannot be copied has to be borrowed.
#[cfg(element)]
fn first(raws: &[Raw]) -> Target {
    refield!(Target { ..raws[0] })
}

#[derive(Refield)]
struct Pair {
    #[deprecated]
    a: u8,
    b: u8,
}

// The same static, read after a written field.
#[cfg(deprecated_last)]
#[deny(deprecated)]
fn pair() -> Pair {
    refield!(Pair { b: 1, ..OLD })
}

struct Closing {
    a: String,
    b: u8,
}

impl Drop for Closing {
    fn drop(&mut self) {}
}

#[derive(Refield)]
struct Taking {
    a: String,
}

// A source with a destructor cannot give up a field that is not `Copy`.
#[cfg(destructor)]
fn take(closing: Closing) -> Taking {
    refield!(Taking { ..closing })
}
