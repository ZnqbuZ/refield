//! Names of the user that are keywords, or the same as generated ones.

use super::*;

// ---------------------------------------------------------------------------
// Call-site local variable hygiene against macro temporaries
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
    // Every one of these names is also used by the expansion for a
    // `Span::mixed_site()` binding. The call site must keep referring to the
    // caller's bindings in both field expressions and the source.
    let __refield_source = 10_i32;
    let __refield_value = 20_i32;
    let __refield_base = 30_i32;
    let __refield_marker = 40_i32;

    // Place source: the caller's bindings resolve inside the explicit fields.
    let raw = HygieneCollisionRaw { a: 1, b: 2 };
    let target = refield!(HygieneCollisionTarget {
        a: __refield_source + __refield_marker,
        b: __refield_value + __refield_base,
        ..raw
    });
    assert_eq!(target, HygieneCollisionTarget { a: 50, b: 50 });

    // Value source: the macro binds `__refield_source` itself, so the caller's
    // binding of the same name must stay untouched inside the explicit fields
    // and usable afterwards.
    let target = refield!(HygieneCollisionTarget {
        HygieneCollisionRaw { a: 7, b: 8 }..,
        a: __refield_source,
        b: __refield_marker + __refield_value + __refield_base,
    });
    assert_eq!(target, HygieneCollisionTarget { a: 10, b: 90 });
    assert_eq!(__refield_source, 10);

    // Place source: `..__refield_source` and `__refield_source..` must resolve
    // to the caller's binding even though the macro also names its value
    // binding `__refield_source`.
    let __refield_source = HygieneCollisionRaw { a: 3, b: 4 };
    let target = refield!(HygieneCollisionTarget { ..__refield_source });
    assert_eq!(target, HygieneCollisionTarget { a: 3, b: 4 });
    let target = refield!(HygieneCollisionTarget { __refield_source.., b: 9 });
    assert_eq!(target, HygieneCollisionTarget { a: 3, b: 9 });
    assert_eq!(__refield_source.b, 4);

    // The companion macro spelling is hygienic in the same way.
    let raw = HygieneCollisionRaw { a: 5, b: 6 };
    let target = HygieneCollisionTarget! {
        a: __refield_value + __refield_base + __refield_marker,
        ..raw
    };
    assert_eq!(target, HygieneCollisionTarget { a: 90, b: 6 });
}

/// Fields called like a keyword.
mod keyword_names {
    use refield::{Refield, refield};

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Keywords {
        r#type: u8,
        r#match: u8,
    }

    // No keyword in Rust 2021, the edition of this crate.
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
