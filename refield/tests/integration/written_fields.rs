//! Written fields, which behave like in a struct literal.

use super::*;

// ---------------------------------------------------------------------------
// Written fields behave like in a struct literal
// ---------------------------------------------------------------------------

// The generated struct literal contains the written fields as they are. So types, attributes,
// parentheses, and the lifetimes of temporaries are the same as in a struct literal of the
// user.
mod native_positions {
    use super::*;
    use std::fmt::Display;

    #[allow(dead_code)]
    struct Raw {
        g: String,
        n: u8,
    }

    #[derive(Refield)]
    #[allow(dead_code)]
    struct InferenceTarget<X> {
        f: fn(&X) -> usize,
        g: X,
        n: u8,
    }

    #[derive(Refield)]
    struct AutoRaw {
        a: i32,
        b: i32,
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct ParenTarget {
        n: u8,
    }

    #[test]
    fn explicit_fields_keep_closure_inference_and_coercion() {
        // The type of the closure parameter follows from the type of the field.
        let target: InferenceTarget<String> = refield!(InferenceTarget {
            Raw {
                g: "text".into(),
                n: 1,
            }..,
            f: |s| s.len(),
        });
        assert_eq!((target.f)(&"abcd".to_owned()), 4);
        assert_eq!(target.n, 1);

        // The type of a field is known, so its value is coerced to it, wherever the source is
        // written: `&String` to `&str`, `&[u8; 2]` to `&[u8]`, a function to a function pointer,
        // and `Box<i32>` to `Box<dyn Display>`.
        #[derive(Refield)]
        struct Coerced<'a> {
            text: &'a str,
            slice: &'a [u8],
            f: fn(&str) -> usize,
            shown: Box<dyn Display>,
            n: u8,
        }
        let owned = String::from("owned");
        let raw = || Raw {
            g: String::new(),
            n: 3,
        };
        let place = raw();
        let targets = [
            refield!(Coerced {
                raw()..,
                text: &owned,
                slice: &[1, 2],
                f: |text| text.len(),
                shown: Box::new(7),
            }),
            refield!(Coerced {
                place..,
                text: &owned,
                slice: &[1, 2],
                f: |text| text.len(),
                shown: Box::new(7),
            }),
            refield!(Coerced {
                text: &owned,
                slice: &[1, 2],
                f: str::len,
                shown: Box::new(7),
                ..place
            }),
        ];
        for target in targets {
            assert_eq!(
                (target.text, target.slice, target.n),
                ("owned", &[1, 2][..], 3)
            );
            assert_eq!(
                ((target.f)("abc"), target.shown.to_string()),
                (3, "7".into())
            );
        }
    }

    #[test]
    #[deny(unused_parens)]
    fn explicit_fields_keep_native_paren_diagnostics() {
        // A value in parentheses, as in `n: (1)`.
        let target = refield!(ParenTarget {
            AutoRaw { a: 0, b: 0 }..,
            n: (1),
        });
        assert_eq!(target, ParenTarget { n: 1 });
    }

    #[test]
    fn an_all_explicit_construction_still_evaluates_its_value_source_once() {
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        fn make() -> AutoRaw {
            CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            AutoRaw { a: 1, b: 2 }
        }

        #[derive(Refield, Debug, PartialEq, Eq)]
        struct Both {
            a: i32,
            b: i32,
        }

        let target = refield!(Both {
            make()..,
            a: 10,
            b: 20,
        });
        assert_eq!(target, Both { a: 10, b: 20 });
        assert_eq!(CALLS.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn a_temporary_guard_in_a_written_field_never_overlaps_the_source() {
        let cell = std::cell::RefCell::new(1_i32);
        let make = || AutoRaw {
            a: *cell.borrow() + 10,
            b: 0,
        };

        // The source borrows the cell only while it is evaluated, which is before the written
        // field borrows the cell mutably.
        let target: AutoRaw = refield!(AutoRaw { make().., a: *cell.borrow_mut() + 100 });
        assert_eq!(target.a, 101);
    }
}

// ---------------------------------------------------------------------------
// A construction inside of another one
// ---------------------------------------------------------------------------

#[allow(dead_code)]
struct LayerInnerRaw {
    value: i32,
    label: String,
    dropped: NonClone,
}

#[allow(dead_code)]
struct LayerOuterRaw {
    name: String,
    tag: NonClone,
    inner: LayerInnerRaw,
    count: u32,
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct LayerInner {
    value: i32,
    label: String,
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct LayerOuter {
    name: String,
    tag: NonClone,
    count: u32,
    inner: LayerInner,
}

#[test]
fn nested_refield_expands_inner_and_outer_layers_across_types() {
    let raw = LayerOuterRaw {
        name: "outer".into(),
        tag: NonClone("moved-tag".into()),
        inner: LayerInnerRaw {
            value: 1,
            label: "inner".into(),
            dropped: NonClone("inner-unused".into()),
        },
        count: 2,
    };

    // The field `tag` is moved out before the construction.
    let tag = raw.tag;

    let outer = refield!(LayerOuter {
        // `tag` is written, so it is not read from `raw`.
        tag,
        // The inner construction moves fields out of `raw.inner`, and the outer one moves
        // `raw.name` and `raw.count` afterwards.
        inner: refield!(LayerInner {
            value: raw.inner.value + 10,
            ..raw.inner
        }),
        ..raw
    });

    assert_eq!(
        outer,
        LayerOuter {
            name: "outer".into(),
            tag: NonClone("moved-tag".into()),
            count: 2,
            inner: LayerInner {
                value: 11,
                label: "inner".into(),
            },
        }
    );
}
