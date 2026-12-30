//! An error in a written field points to the code of this field, like in a struct literal. Each
//! `--cfg` enables a construction with one error.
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

type Alias = Target;

fn main() {
    let raw = Raw { a: 1, b: 2 };
    #[cfg(unknown)]
    let _ = refield!(Target { raw.., missing: 3 });
    #[cfg(duplicate)]
    let _ = refield!(Target { raw.., a: 3, a: 4 });
    #[cfg(wrong_type)]
    let _ = refield!(Target { raw.., a: "three" });
    // An invalid attribute on a written field. The error points to the attribute. The compiler
    // reports it twice, because the attribute is in the carrier (see `Prepare`) and in the
    // struct literal.
    #[cfg(malformed)]
    let _ = refield!(Target {
        raw..,
        #[cfg(a, b)]
        a: 3,
    });
    // The field `a` has no default that `_` could stand for.
    #[cfg(no_default)]
    let _ = refield!(Target { raw.., a: _ });
    // The value is missing, which the closing brace shows.
    #[cfg(no_value)]
    let _ = refield!(Target { raw.., a: });
    // An error about the whole construction is not at the definition of the struct.
    #[cfg(wrong_result)]
    let _: u8 = refield!(Target { ..raw });
    // `Target! { ... }` does not know where it is called, so such an error points to the body.
    #[cfg(wrong_result_direct)]
    let _: u8 = Target! { b: 1, ..raw };
    #[cfg(missing_direct)]
    let _ = Target! { a: 1 };
    // The struct literal has the path after `as`, so this is where a field is missing.
    #[cfg(missing_as)]
    let _ = refield!(Alias as Target { a: 1 });
    let target = refield!(Target { raw.., a: 3 });
    assert_eq!((target.a, target.b), (3, 2));
    println!("field_diagnostics ok");
}

trait Build {
    type Output;
    type Generic<'a>;
    fn build() -> Self::Output;
}

/// If a field is missing, the error is not at the definition of the associated type, also if the
/// struct literal has the path that is written there.
#[cfg(any(missing_in_impl, missing_omitted))]
#[refield::refieldable]
impl Build for Raw {
    type Output = Target;
    type Generic<'a> = Target;

    fn build() -> Self::Output {
        #[cfg(missing_omitted)]
        let _ = refield!(<Self as Build>::Generic { a: 1 });
        #[cfg(missing_in_impl)]
        let _ = refield!(<Self as Build>::Output { a: 1 });
        Target { a: 1, b: 2 }
    }
}
