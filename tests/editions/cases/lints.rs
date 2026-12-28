//! The code of the user causes the same lints as without the macros. The file compiles with
//! `deny`, and each `--cfg` enables code that must cause an error.
#![allow(dead_code)]
#![deny(deprecated, unused_must_use, unused_parens, unused_variables, unfulfilled_lint_expectations)]
use refield::{Refield, refield};

struct Raw {
    a: u32,
    b: u32,
}

#[deprecated]
fn old_raw() -> Raw {
    Raw { a: 1, b: 2 }
}

#[deprecated]
fn old_value() -> u32 {
    3
}

fn raw() -> Raw {
    Raw { a: 1, b: 2 }
}

#[must_use]
fn must_use() -> u32 {
    4
}

#[derive(Refield)]
struct Plain {
    a: u32,
    b: u32,
}

// The field that is read from the source is deprecated.
#[derive(Refield)]
struct OldFirst {
    #[deprecated]
    a: u32,
    b: u32,
}

#[allow(deprecated)]
struct OldSourceField {
    #[deprecated]
    a: u32,
    b: u32,
}

#[forbid(deprecated)]
fn clean_under_forbid() -> Plain {
    // The struct has no deprecated field, so the generated code contains no `allow`, which
    // would be an error inside of `forbid`.
    refield!(Plain { raw().., b: 5 })
}

fn main() {
    // A deprecated field that is read from the source causes no warning.
    let t = refield!(OldFirst { raw().., b: 5 });
    let _ = t.b;
    // The `expect` on a written field applies to this field.
    let t = refield!(Plain { raw().., #[expect(deprecated)] b: old_value() });
    let _ = (t.a, t.b);
    let _ = clean_under_forbid();

    // An attribute on a field, such as `cfg`, does not hide lints in the value of the field.
    #[cfg(attributed)]
    let _ = refield!(Plain { raw().., #[cfg(all())] a: { let unused = 1; (2) }, b: { must_use(); 5 } });
    // The `allow` on a written field does not apply to the source.
    #[cfg(field_allow)]
    let _ = refield!(Plain { { let unused = 1; raw() }.., #[allow(unused_variables)] b: { let x = 1; 5 } });
    // The `expect` on a written field does not apply to the source.
    #[cfg(field_expect)]
    let _ = refield!(Plain { old_raw().., #[expect(deprecated)] b: 5 });
    // A deprecated field of the source causes a warning if the field of the struct is not
    // deprecated.
    #[cfg(source_field)]
    let _ = refield!(Plain { OldSourceField { a: 1, b: 2 }.. });
    // The same as `field_allow`, if every field is written, so that none is read from the
    // source.
    #[cfg(all_written)]
    let _ = refield!(Plain { old_raw().., a: 1, #[allow(deprecated)] b: old_value() });
    // The generated `allow` for a deprecated field does not apply to the source.
    #[cfg(deprecated_target)]
    let _ = refield!(OldFirst { old_raw().., b: 5 });
    println!("lints ok");
}
