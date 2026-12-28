//! Names of the user that are keywords, or the same as generated ones.

use super::*;

// ---------------------------------------------------------------------------
// Variables of the user with the names of generated ones
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct HygieneCollisionTarget {
    a: i32,
    b: i32,
}

#[allow(dead_code)]
struct HygieneCollisionRaw {
    a: i32,
    b: i32,
}

#[test]
fn call_site_locals_named_like_macro_temporaries_do_not_collide() {
    // Variables in the generated code have names like these. In the code of the user, the names
    // still mean the variables of the user.
    let __refield_source = 10_i32;
    let __refield_value = 20_i32;
    let __refield_base = 30_i32;
    let __refield_marker = 40_i32;

    // In the written fields, with a name as the source.
    let raw = HygieneCollisionRaw { a: 1, b: 2 };
    let target = refield!(HygieneCollisionTarget {
        a: __refield_source + __refield_marker,
        b: __refield_value + __refield_base,
        ..raw
    });
    assert_eq!(target, HygieneCollisionTarget { a: 50, b: 50 });

    // In the written fields, with a value as the source. The generated code binds it to a
    // variable `__refield_source` of its own.
    let target = refield!(HygieneCollisionTarget {
        HygieneCollisionRaw { a: 7, b: 8 }..,
        a: __refield_source,
        b: __refield_marker + __refield_value + __refield_base,
    });
    assert_eq!(target, HygieneCollisionTarget { a: 10, b: 90 });
    assert_eq!(__refield_source, 10);

    // In the source.
    let __refield_source = HygieneCollisionRaw { a: 3, b: 4 };
    let target = refield!(HygieneCollisionTarget { ..__refield_source });
    assert_eq!(target, HygieneCollisionTarget { a: 3, b: 4 });
    let target = refield!(HygieneCollisionTarget { __refield_source.., b: 9 });
    assert_eq!(target, HygieneCollisionTarget { a: 3, b: 9 });
    assert_eq!(__refield_source.b, 4);

    // The same with the companion macro.
    let raw = HygieneCollisionRaw { a: 5, b: 6 };
    let target = HygieneCollisionTarget! {
        a: __refield_value + __refield_base + __refield_marker,
        ..raw
    };
    assert_eq!(target, HygieneCollisionTarget { a: 90, b: 6 });
}

/// Fields with the name of a keyword.
mod keyword_names {
    use refield::{Refield, refield};

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Keywords {
        r#type: u8,
        r#match: u8,
    }

    // `gen` is a keyword in Rust 2024, but not in this crate, which uses Rust 2021.
    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Generation {
        gen: u8,
    }

    #[test]
    fn a_name_can_be_a_keyword_of_a_later_edition() {
        #[derive(Clone, Copy)]
        struct Raw {
            gen: u8,
        }
        let raw = Raw { gen: 1 };
        let expected = Generation { gen: 1 };
        assert_eq!(refield!(Generation { ..raw }), expected);
        assert_eq!(refield!(Generation { gen: 1, ..raw }), expected);
        assert_eq!(refield!(Generation { r#gen: 1, ..raw }), expected);
    }

    #[test]
    fn raw_identifiers_are_read_by_name() {
        struct Raw {
            r#type: u8,
            r#match: u8,
        }
        let raw = Raw {
            r#type: 1,
            r#match: 2,
        };
        let expected = Keywords {
            r#type: 1,
            r#match: 3,
        };
        assert_eq!(refield!(Keywords { r#match: 3, ..raw }), expected);
        assert_eq!(refield!(Keywords { raw.., r#type: 1 }).r#match, 2);
    }
}
