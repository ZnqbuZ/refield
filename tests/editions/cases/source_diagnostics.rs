//! If a field cannot be read from the source, the error points to the source that the user has
//! written. If the types are different, it also shows the field in the struct. The generated
//! code hides no lints in the code of the user. Each `--cfg` enables a case with one error.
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

// The generated code allows the use of the deprecated field `a`. The use of the deprecated
// static `OLD`, which the user has written, is still reported.
#[cfg(deprecated_name)]
#[deny(deprecated)]
fn legacy() -> Legacy {
    refield!(Legacy { ..OLD })
}

// The lints in a default are reported.
#[cfg(unused_in_default)]
#[deny(unused_variables)]
mod default {
    #[derive(refield::Refield)]
    struct Defaulted {
        #[refield(default = { let x = 1; 5 })]
        a: u8,
    }
}

// The names of the generated methods cause no warnings.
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

// A lifetime that is too short. The error points to the source, and not to the field in the
// struct.
#[cfg(lifetime)]
fn outlive<'a>(raw: Borrowed<'a>) -> Eternal {
    refield!(Eternal { ..raw })
}

// A field cannot be moved out of an element. The error suggests to borrow the element.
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

// The same as `deprecated_name`, if a field is written before the source.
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

// A field cannot be moved out of a source that implements `Drop`.
#[cfg(destructor)]
fn take(closing: Closing) -> Taking {
    refield!(Taking { ..closing })
}

// The source starts with a token of a macro from another crate, and ends with a token of the call.
// The error points to the call, and not to the struct.
#[cfg(another_crate)]
fn part(whole: (Raw, Wrong)) -> Target {
    library2024::from_part!(Target, whole.1)
}
