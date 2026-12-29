//! Written fields, which behave like in a struct literal.

use super::*;

// ---------------------------------------------------------------------------
// Explicit fields keep their native literal position
// ---------------------------------------------------------------------------

// Written fields are emitted verbatim in the final struct literal, which is
// the tail of the expansion, so they stay native field initializers: coercion
// and inference sites, attributes, parentheses, and temporary lifetime
// extension are the ones of a plain literal.
mod native_positions {
    use super::*;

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
        // A closure parameter is only known from the field's expected type.
        let target: InferenceTarget<String> = refield!(InferenceTarget {
            Raw {
                g: "text".into(),
                n: 1,
            }..,
            f: |s| s.len(),
        });
        assert_eq!((target.f)(&"abcd".to_owned()), 4);
        assert_eq!(target.n, 1);

        // `&String` coerces to `&str` at the field, not inside a temporary.
        #[derive(Refield, Debug, PartialEq, Eq)]
        struct Borrowing<'a> {
            text: &'a str,
            n: u8,
        }
        let owned = String::from("owned");
        let target = refield!(Borrowing {
            Raw {
                g: String::new(),
                n: 0,
            }..,
            text: &owned,
            n: 2,
        });
        assert_eq!(
            target,
            Borrowing {
                text: "owned",
                n: 2
            }
        );
    }

    #[test]
    #[deny(unused_parens)]
    fn explicit_fields_keep_native_paren_diagnostics() {
        // `n: (1)` is legal in a native literal, so it has to stay legal here.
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

        // A value source is written first, so it has already released its
        // borrow when the written field's `RefMut` is created.
        let target: AutoRaw = refield!(AutoRaw { make().., a: *cell.borrow_mut() + 100 });
        assert_eq!(target.a, 101);
    }
}

// ---------------------------------------------------------------------------
// Nested `refield!` and cross-layer partial moves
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

    // Partial move a non-`Copy` field out of `raw` before the macro runs.
    let tag = raw.tag;

    let outer = refield!(LayerOuter {
        // Hand the moved value back explicitly, so `..raw` never touches it.
        tag,
        // The inner expansion consumes `raw.inner` field by field while the
        // outer expansion still moves `raw.name` and `raw.count` afterwards.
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
