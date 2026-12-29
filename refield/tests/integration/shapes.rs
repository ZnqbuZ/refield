//! Every kind of struct: tuple structs, structs without fields, with `Drop`, or with a `?Sized`
//! parameter.

use super::*;

// ---------------------------------------------------------------------------
// Tuple structs and unit structs
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct TupleTarget(i32, String, u8);

#[allow(dead_code)]
struct TupleSource(i32, String, u8, bool);

#[derive(Refield, Debug, PartialEq, Eq)]
struct UnitTarget;

#[test]
fn tuple_and_unit_structs_are_supported() {
    let src = TupleSource(10, "tuple".into(), 3, true);
    let t = refield!(TupleTarget {
        0: src.0 + 5,
        ..src
    });
    assert_eq!(t, TupleTarget(15, "tuple".into(), 3));

    let unit = refield!(UnitTarget { ..src });
    assert_eq!(unit, UnitTarget);
    let unit2 = refield!(UnitTarget {});
    assert_eq!(unit2, UnitTarget);
}

#[derive(Refield, Debug, PartialEq, Eq)]
#[refield(ref)]
struct WithoutFields {
    #[cfg(any())]
    value: u8,
}

#[test]
fn cfg_can_leave_a_struct_without_fields() {
    let target = refield!(WithoutFields { ..() });
    assert_eq!(target, WithoutFields {});
}

// ---------------------------------------------------------------------------
// Field-less targets still evaluate their value source once
// ---------------------------------------------------------------------------

mod field_less_targets {
    use super::*;

    static EVALUATIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    #[allow(dead_code)]
    struct Raw {
        x: i32,
    }

    fn make() -> Raw {
        EVALUATIONS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Raw { x: 1 }
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Unit;

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct AllCfgRemoved {
        #[cfg(any())]
        removed: NonExistentType,
    }

    #[test]
    fn a_unit_struct_still_evaluates_its_value_source() {
        // A field-less literal has no initializer to carry the source, so the
        // binding moves after the literal; the source still runs exactly once.
        EVALUATIONS.store(0, std::sync::atomic::Ordering::SeqCst);
        let _unit: Unit = refield!(Unit { ..make() });
        assert_eq!(EVALUATIONS.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn a_schema_removed_by_cfg_still_evaluates_its_value_source() {
        EVALUATIONS.store(0, std::sync::atomic::Ordering::SeqCst);
        let _empty: AllCfgRemoved = refield!(AllCfgRemoved { ..make() });
        assert_eq!(EVALUATIONS.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}

// ---------------------------------------------------------------------------
// Conventional Rust targets keep their literal shape
// ---------------------------------------------------------------------------

mod literal_shapes {
    use super::*;

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Tuple(u8, u8);

    #[allow(dead_code)]
    struct TupleRaw(u8, u8);

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Defaulted<X = String> {
        val: X,
    }

    #[allow(dead_code)]
    struct DefaultedRaw {
        val: u32,
    }

    #[test]
    fn tuple_structs_take_numbered_fields() {
        let target: Tuple = refield!(Tuple { TupleRaw(3, 4).., 0: 9 });
        assert_eq!(target, Tuple(9, 4));
    }

    #[test]
    fn default_generic_parameters_are_not_captured_eagerly() {
        // The field decides `X`; a projection-based design would have used the
        // declared default `String` here instead.
        let target: Defaulted<u32> = refield!(Defaulted { DefaultedRaw { val: 1 }.., val: 42u32 });
        assert_eq!(target.val, 42);
    }
}

// ---------------------------------------------------------------------------
// `?Sized` structs derive cleanly
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct UnsizedHolder<T: ?Sized> {
    head: u8,
    // The helper returns the `T: ?Sized` itself by value. It requires `T` to be
    // `Sized`, so the attribute only says what the default needs.
    #[refield(default(where T: Default || T::default()))]
    tail: T,
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct UnsizedRef<'a, T: ?Sized> {
    #[refield(default = 42)]
    id: u32,
    ptr: &'a T,
}

#[test]
fn unsized_type_parameters_derive_and_construct() {
    #[allow(dead_code)]
    struct HolderRaw {
        head: u8,
        tail: u8,
    }

    let raw = HolderRaw { head: 1, tail: 7 };
    let held = refield!(UnsizedHolder::<u8> { ..raw });
    assert_eq!(held.head, 1);
    assert_eq!(held.tail, 7);
    let held = refield!(UnsizedHolder::<u8> { head: 2 });
    assert_eq!((held.head, held.tail), (2, 0));

    #[allow(dead_code)]
    struct RefRaw<'a> {
        id: u32,
        ptr: &'a str,
    }
    let text = "unsized";
    let raw = RefRaw { id: 41, ptr: text };
    let target: UnsizedRef<'_, str> = refield!(UnsizedRef::<str> { ..raw });
    assert_eq!((target.id, target.ptr), (41, "unsized"));
    let target = refield!(UnsizedRef::<str> { ptr: "written" });
    assert_eq!((target.id, target.ptr), (42, "written"));
}

// ---------------------------------------------------------------------------
// `Drop` targets and sources, const generics, bounds, and projections
// ---------------------------------------------------------------------------

mod drop_and_const_generic_targets {
    use super::*;
    use std::marker::PhantomData;

    thread_local!(static DROPS: Events = const { Events::new(Vec::new()) });

    #[derive(Refield, Debug)]
    struct Guarded {
        name: String,
        tags: Vec<&'static str>,
    }

    impl Drop for Guarded {
        fn drop(&mut self) {
            record(&DROPS, "drop Guarded");
        }
    }

    struct GuardedRaw {
        name: String,
        tags: Vec<&'static str>,
    }

    fn guarded_raw() -> GuardedRaw {
        GuardedRaw {
            name: "raw".into(),
            tags: vec!["tag"],
        }
    }

    #[test]
    fn a_drop_target_with_non_copy_fields_is_built_in_every_position() {
        DROPS.take();
        let place = guarded_raw();
        let front_place = refield!(Guarded { place.., name: "front place".into() });
        let place = guarded_raw();
        let back_place = refield!(Guarded {
            name: "back place".into(),
            ..place
        });
        let front_value = refield!(Guarded { guarded_raw().., name: "front value".into() });
        let bare_value = refield!(Guarded { ..guarded_raw() });
        assert_eq!(
            (
                front_place.name.as_str(),
                back_place.name.as_str(),
                front_value.name.as_str(),
                bare_value.name.as_str(),
            ),
            ("front place", "back place", "front value", "raw")
        );
        assert_eq!(bare_value.tags, ["tag"]);
        // No intermediate `Guarded` is built, so nothing has been dropped yet.
        assert!(DROPS.with_borrow(Vec::is_empty));
        drop((front_place, back_place, front_value, bare_value));
        assert_eq!(DROPS.take().len(), 4);
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Frame<const N: usize> {
        data: [u8; N],
        label: String,
    }

    impl<const N: usize> Drop for Frame<N> {
        fn drop(&mut self) {}
    }

    #[allow(dead_code)]
    struct FrameRaw<const N: usize> {
        data: [u8; N],
        spare: u8,
    }

    const fn frame_from_place<const N: usize>(raw: FrameRaw<N>) -> Frame<N> {
        refield!(Frame { raw.., label: String::new() })
    }

    const fn frame_from_value() -> Frame<2> {
        refield!(Frame { FrameRaw { data: [7, 8], spare: 0 }.., label: String::new() })
    }

    #[test]
    fn const_generic_drop_targets_build_in_const_fn() {
        const PLACE: Frame<3> = frame_from_place(FrameRaw {
            data: [1, 2, 3],
            spare: 0,
        });
        const VALUE: Frame<2> = frame_from_value();
        assert_eq!(PLACE.data, [1, 2, 3]);
        assert_eq!(VALUE.data, [7, 8]);
    }

    trait Codec {
        type Wire;
    }

    struct Json;

    impl Codec for Json {
        type Wire = String;
    }

    #[derive(Refield)]
    struct Message<'a, C: Codec, const N: usize>
    where
        C::Wire: Clone,
    {
        body: C::Wire,
        header: &'a str,
        bytes: [u8; N],
        #[refield(default)]
        codec: PhantomData<C>,
    }

    struct MessageRaw {
        body: String,
        bytes: [u8; 2],
    }

    #[test]
    fn lifetimes_const_generics_bounds_and_projections_instantiate() {
        let header = String::from("header");
        let message = refield!(Message::<Json, 2> {
            MessageRaw {
                body: "body".into(),
                bytes: [1, 2],
            }..,
            header: &header,
            codec: _,
        });
        assert_eq!(
            (message.body.as_str(), message.header, message.bytes),
            ("body", "header", [1, 2])
        );
    }

    struct DropRaw {
        n: u8,
        label: &'static str,
    }

    impl Drop for DropRaw {
        fn drop(&mut self) {}
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Copied {
        n: u8,
        label: &'static str,
    }

    #[test]
    fn copy_fields_are_read_from_a_drop_source() {
        // Moving a non-`Copy` field out of such a source is E0509, exactly as
        // natively; see the compile-fail doctests in `refield/src/lib.rs`.
        let raw = DropRaw { n: 1, label: "raw" };
        let front = refield!(Copied { raw.., n: 2 });
        let back = refield!(Copied { n: 3, ..raw });
        let value = refield!(Copied { DropRaw { n: 4, label: "value" }.. });
        assert_eq!(front, Copied { n: 2, label: "raw" });
        assert_eq!(back, Copied { n: 3, label: "raw" });
        assert_eq!(
            value,
            Copied {
                n: 4,
                label: "value"
            }
        );
    }
}
