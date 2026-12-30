//! Names and values as sources.

use super::*;

// ---------------------------------------------------------------------------
// Moves and borrows of single fields, and constructions in `const`
// ---------------------------------------------------------------------------

#[allow(dead_code)]
struct RawMove {
    id: NonClone,
    name: NonClone,
    payload: NonClone,
    extra: NonClone,
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct ParsedMove {
    id_len: usize,
    name: NonClone,
    payload: NonClone,
}

#[test]
fn partial_move_before_and_borrow_during_spread_without_clone() {
    let raw = RawMove {
        id: NonClone("id-001".into()),
        name: NonClone("gateway".into()),
        payload: NonClone("body".into()),
        extra: NonClone("dropped".into()),
    };

    // The field `id` is moved out before the construction.
    let moved_id = raw.id;

    // A written field can use what has been moved out, and borrow fields that `..raw` moves
    // afterwards.
    let parsed = refield!(ParsedMove {
        id_len: moved_id.0.len() + raw.name.0.len() + raw.payload.0.len(),
        ..raw
    });

    assert_eq!(parsed.id_len, 6 + 7 + 4);
    assert_eq!(parsed.name, NonClone("gateway".into()));
    assert_eq!(parsed.payload, NonClone("body".into()));
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct ConstTarget {
    a: i32,
    b: i32,
}

struct ConstRaw {
    a: i32,
    b: i32,
}

const fn build_const(raw: ConstRaw) -> ConstTarget {
    refield!(ConstTarget {
        a: raw.a + 10,
        ..raw
    })
}

#[test]
fn works_in_const_fn() {
    const RESULT: ConstTarget = build_const(ConstRaw { a: 5, b: 20 });
    assert_eq!(RESULT, ConstTarget { a: 15, b: 20 });
}

#[test]
fn attributes_keep_a_place_source_usable_after_a_partial_move() {
    let raw = RawMove {
        id: NonClone("id-002".into()),
        name: NonClone("gateway".into()),
        payload: NonClone("body".into()),
        extra: NonClone("dropped".into()),
    };

    let moved_id = raw.id;
    let parsed = refield!(ParsedMove {
        #[cfg(all())]
        id_len: moved_id.0.len() + raw.name.0.len(),
        ..raw
    });
    assert_eq!(parsed.id_len, 6 + 7);
    assert_eq!(parsed.name, NonClone("gateway".into()));
}

// ---------------------------------------------------------------------------
// Sources in a box, fields without a value, and a source that is not read
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct BoxTarget {
    a: i32,
    b: String,
    c: NonClone,
}

#[allow(dead_code)]
struct BoxSource {
    a: i32,
    b: String,
    c: NonClone,
    unused: NonClone,
}

#[test]
fn boxed_rest_supports_partial_move_and_spread() {
    let boxed_raw = Box::new(BoxSource {
        a: 1,
        b: "boxed".into(),
        c: NonClone("boxed-c".into()),
        unused: NonClone("dropped".into()),
    });

    // Each automatic field is moved out of the box, as in `boxed_raw.b`, after the written
    // field has been evaluated.
    let target = refield!(BoxTarget {
        a: boxed_raw.a + 10,
        ..(boxed_raw)
    });

    assert_eq!(target.a, 11);
    assert_eq!(target.b, "boxed");
    assert_eq!(target.c, NonClone("boxed-c".into()));
    assert_eq!(boxed_raw.unused, NonClone("dropped".into()));
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct ShorthandTarget {
    a: i32,
    b: String,
    c: i32,
}

#[allow(dead_code)]
struct ShorthandRaw {
    a: i32,
    b: String,
    c: i32,
}

#[test]
fn shorthand_field_initialization_mixes_with_spread() {
    let a = 40;
    let raw = ShorthandRaw {
        a: 1,
        b: "shorthand".into(),
        c: 3,
    };

    // `a` means `a: a`, as in every struct literal.
    let target = refield!(ShorthandTarget { a, ..raw });
    assert_eq!(
        target,
        ShorthandTarget {
            a: 40,
            b: "shorthand".into(),
            c: 3,
        }
    );

    // The same with the companion macro.
    let a = 41;
    let raw = ShorthandRaw {
        a: 2,
        b: "companion".into(),
        c: 4,
    };
    let target = ShorthandTarget! { a, ..raw };
    assert_eq!(
        target,
        ShorthandTarget {
            a: 41,
            b: "companion".into(),
            c: 4,
        }
    );
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct FullyOverriddenTarget {
    a: i32,
    b: i32,
    #[refield(default = 7)]
    c: i32,
}

#[allow(dead_code)]
struct FullyOverriddenRaw {
    a: i32,
    b: i32,
    c: i32,
    untouched: i32,
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct NoRestTarget {
    a: i32,
    #[refield(default = 7)]
    b: i32,
    #[refield(default = String::from("default"))]
    c: String,
}

#[test]
fn defaults_fill_fields_when_rest_is_omitted() {
    // There is no source, so `b` and `c` get their defaults.
    let target = refield!(NoRestTarget { a: 1 });
    assert_eq!(
        target,
        NoRestTarget {
            a: 1,
            b: 7,
            c: "default".into(),
        }
    );
}

#[test]
#[deny(unused_variables)]
fn fully_overridden_place_rest_stays_warning_free() {
    let raw = FullyOverriddenRaw {
        a: 1,
        b: 2,
        c: 3,
        untouched: 4,
    };

    // No field is read from `raw`, but the compiler does not report it as unused.
    let target = refield!(FullyOverriddenTarget {
        a: 10,
        b: 20,
        c: 30,
        ..raw
    });

    assert_eq!(
        target,
        FullyOverriddenTarget {
            a: 10,
            b: 20,
            c: 30,
        }
    );
}

// ---------------------------------------------------------------------------
// Sources that implement `Deref`
// ---------------------------------------------------------------------------

// `Deref` returns `first_raw` on the first call, and `second_raw` afterwards. If each field
// called it, the result would be a mix of both: `a` from the first and `b` from the second,
// which is `(1, 20)`.
struct InnerWrapper {
    first_raw: DerefRaw,
    second_raw: DerefRaw,
    inner_calls: Cell<usize>,
}

impl Deref for InnerWrapper {
    type Target = DerefRaw;

    fn deref(&self) -> &Self::Target {
        let call = self.inner_calls.get() + 1;
        self.inner_calls.set(call);
        if call == 1 {
            &self.first_raw
        } else {
            &self.second_raw
        }
    }
}

struct OuterWrapper {
    inner: InnerWrapper,
    outer_calls: Cell<usize>,
}

impl Deref for OuterWrapper {
    type Target = InnerWrapper;

    fn deref(&self) -> &Self::Target {
        self.outer_calls.set(self.outer_calls.get() + 1);
        &self.inner
    }
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct DerefTarget {
    a: i32,
    b: i32,
}

fn make_inner_wrapper() -> InnerWrapper {
    InnerWrapper {
        first_raw: DerefRaw {
            a: 1,
            b: 10,
            unused: "first".into(),
        },
        second_raw: DerefRaw {
            a: 2,
            b: 20,
            unused: "second".into(),
        },
        inner_calls: Cell::new(0),
    }
}

#[test]
fn custom_deref_wrapper_reads_every_field_from_one_deref() {
    let outer = OuterWrapper {
        inner: make_inner_wrapper(),
        outer_calls: Cell::new(0),
    };

    // A cast is a value, so it is evaluated once, and both `Deref` implementations run once.
    // All fields are then read from the same `DerefRaw`.
    let target = refield!(DerefTarget {
        ..&outer as &DerefRaw
    });
    assert_eq!(target, DerefTarget { a: 1, b: 10 });
    assert_eq!(outer.outer_calls.get(), 1);
    assert_eq!(outer.inner.inner_calls.get(), 1);

    // The wrapper is only borrowed, so it still contains the field `unused`.
    assert_eq!(outer.inner.first_raw.unused, "first");
    assert_eq!(outer.inner.second_raw.unused, "second");

    // `&**outer` is a value as well.
    let outer = OuterWrapper {
        inner: make_inner_wrapper(),
        outer_calls: Cell::new(0),
    };
    let target = refield!(DerefTarget { ..&**outer });
    assert_eq!(target, DerefTarget { a: 1, b: 10 });
    assert_eq!(outer.outer_calls.get(), 1);
    assert_eq!(outer.inner.inner_calls.get(), 1);

    // `outer` is a name, so every field calls `Deref`, as in `outer.a` and `outer.b`. Here,
    // this gives a mix of both.
    let outer = OuterWrapper {
        inner: make_inner_wrapper(),
        outer_calls: Cell::new(0),
    };
    let mixed = refield!(DerefTarget { ..outer });
    assert_eq!(mixed, DerefTarget { a: 1, b: 20 });
}

// ---------------------------------------------------------------------------
// References and casts as sources, and what is left in a source
// ---------------------------------------------------------------------------

#[allow(dead_code)]
struct SharedRefRaw {
    a: i32,
    b: i32,
    c: i32,
    owned: String,
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct SharedRefTarget {
    a: i32,
    b: i32,
    c: i32,
}

#[test]
fn shared_reference_source_copies_copy_fields_by_dot_projection() {
    let raw = SharedRefRaw {
        a: 1,
        b: 2,
        c: 3,
        owned: "kept".into(),
    };
    let reference: &SharedRefRaw = &raw;

    // The fields are copied from behind the reference, and `raw.owned` is not moved.
    let target = refield!(SharedRefTarget { ..reference });
    assert_eq!(target, SharedRefTarget { a: 1, b: 2, c: 3 });
    assert_eq!(raw.owned, "kept");
    assert_eq!(reference.a, 1);

    // The reference is written first. The written field is evaluated after the others are read.
    let target = refield!(SharedRefTarget { reference.., a: reference.a + 10 });
    assert_eq!(target, SharedRefTarget { a: 11, b: 2, c: 3 });

    // The same with a reference that is a value.
    let target = refield!(SharedRefTarget {
        ..&raw as &SharedRefRaw
    });
    assert_eq!(target, SharedRefTarget { a: 1, b: 2, c: 3 });
    assert_eq!(raw.owned, "kept");
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct CastRestTarget;

#[test]
fn cast_expression_in_rest_position_is_a_value_source() {
    // In `..1u8 as u16`, `as` belongs to the expression, and `u16` is not a schema.
    let target = refield!(CastRestTarget { ..1u8 as u16 });
    assert_eq!(target, CastRestTarget);
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct SingleFieldTarget {
    a: i32,
}

#[allow(dead_code)]
struct PlaceDropRaw {
    a: i32,
    spare: DropLogger,
}

#[test]
fn local_place_source_keeps_remaining_fields_until_the_local_drops() {
    thread_local!(static PLACE_LOG: Events = const { Events::new(Vec::new()) });
    let log = &PLACE_LOG;

    let raw = PlaceDropRaw {
        a: 1,
        spare: DropLogger {
            label: "drop spare",
            log,
        },
    };

    // Only `a` is moved out of `raw`. The field `spare` stays there, and is dropped together
    // with `raw`.
    let target = refield!(SingleFieldTarget { ..raw });
    record(log, "after macro");
    drop(raw);

    assert_eq!(target, SingleFieldTarget { a: 1 });
    assert_eq!(log.take(), ["after macro", "drop spare"]);
}

// ---------------------------------------------------------------------------
// Names and values as sources in detail
// ---------------------------------------------------------------------------

/// A source that is a name is read by every field, like in fields that are written by hand. A
/// source that is an operation runs once.
mod names_and_operations {
    use super::{EventLog, Events, record};
    use refield::{Refield, refield};
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::ops::{Deref, Index};
    use std::rc::Rc;

    // This struct is not `Copy`. If the generated code copied or moved it as a whole, the tests
    // would not compile.
    struct Raw {
        a: u8,
        b: u8,
        name: String,
        rest: String,
    }

    const fn raw(a: u8, b: u8) -> Raw {
        Raw {
            a,
            b,
            name: String::new(),
            rest: String::new(),
        }
    }

    fn named(name: &str) -> Raw {
        Raw {
            name: name.into(),
            rest: "rest".into(),
            ..raw(1, 2)
        }
    }

    #[derive(Clone, Copy)]
    struct Pair {
        a: u8,
        b: u8,
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Target {
        a: u8,
        b: u8,
    }

    #[derive(Refield)]
    struct Named {
        a: u8,
        name: String,
    }

    mod config {
        pub static RAW: super::Raw = super::raw(1, 2);
        pub static RAWS: [super::Raw; 2] = [super::raw(1, 2), super::raw(3, 4)];
    }

    trait Defaults {
        const RAW: Raw;
    }

    impl Defaults for Target {
        const RAW: Raw = raw(3, 4);
    }

    impl Target {
        const RAW: Raw = raw(5, 6);
    }

    fn from_defaults<T: Defaults>() -> Target {
        refield!(Target {
            a: 0,
            ..<T as Defaults>::RAW
        })
    }

    #[test]
    fn a_path_is_a_name_in_every_position() {
        use config::RAW;
        // Statics, by their name and by their path.
        assert_eq!(refield!(Target { ..RAW }), Target { a: 1, b: 2 });
        assert_eq!(refield!(Target { ..config::RAW }), Target { a: 1, b: 2 });
        let target = refield!(Target { config::RAW.., b: 0 });
        assert_eq!(target, Target { a: 1, b: 0 });
        let target = refield!(Target {
            a: 0,
            ..config::RAW
        });
        assert_eq!(target, Target { a: 0, b: 2 });
        let target = refield!(Target {
            #[cfg(all())]
            a: 0,
            ..config::RAW
        });
        assert_eq!(target, Target { a: 0, b: 2 });

        let target = refield!(Target {
            a: 0,
            ..Target::RAW
        });
        assert_eq!(target, Target { a: 0, b: 6 });
        assert_eq!(from_defaults::<Target>(), Target { a: 0, b: 4 });
        // A field that is not `Copy` can be moved out of a constant.
        assert_eq!(refield!(Named { ..Target::RAW }).name, "");
        assert_eq!(
            refield!(Named {
                a: 0,
                ..Target::RAW
            })
            .name,
            ""
        );
    }

    #[test]
    fn fields_are_moved_out_of_a_box_by_its_name() {
        let boxed = Box::new(named("first"));
        let target = refield!(Named { ..boxed });
        assert_eq!(
            (target.a, &*target.name, &*boxed.rest),
            (1, "first", "rest")
        );
        let boxed = Box::new(named("front"));
        let target = refield!(Named { boxed.., a: 0 });
        assert_eq!(
            (target.a, &*target.name, &*boxed.rest),
            (0, "front", "rest")
        );
        // `rest` has been moved out of the box before. The construction does not read it, so
        // this is no error.
        let boxed = Box::new(Box::new(named("back")));
        let rest = boxed.rest;
        let target = refield!(Named { a: 0, ..boxed });
        assert_eq!((target.a, &*target.name, &*rest), (0, "back", "rest"));

        struct Holder {
            boxed: Box<Raw>,
            other: u8,
        }
        let holder = Holder {
            boxed: Box::new(named("held")),
            other: 3,
        };
        let target = refield!(Named {
            a: holder.other,
            ..holder.boxed
        });
        assert_eq!((target.a, &*target.name), (3, "held"));
        assert_eq!(holder.boxed.rest, "rest");
    }

    #[test]
    fn a_dereferenced_box_is_moved_as_a_whole() {
        let target = refield!(Named {
            ..*Box::new(named("value"))
        });
        assert_eq!((target.a, &*target.name), (1, "value"));
        let boxed = Box::new(named("front"));
        let target = refield!(Named { *boxed.., a: 0 });
        assert_eq!((target.a, &*target.name), (0, "front"));
    }

    /// Counts the calls of `Index` and `Deref`.
    struct Counted<T>(T, Cell<usize>);

    impl<T> Counted<T> {
        fn new(value: T) -> Self {
            Self(value, Cell::new(0))
        }

        fn count(&self) {
            self.1.set(self.1.get() + 1);
        }
    }

    impl<T> Index<usize> for Counted<T> {
        type Output = T;

        fn index(&self, _: usize) -> &T {
            self.count();
            &self.0
        }
    }

    impl<T> Deref for Counted<T> {
        type Target = T;

        fn deref(&self) -> &T {
            self.count();
            &self.0
        }
    }

    #[derive(Refield)]
    struct Three {
        a: u8,
        b: u8,
        c: u8,
    }

    #[test]
    fn an_operation_runs_once_however_many_fields_are_read() {
        let copied = Counted::new(Pair { a: 1, b: 2 });
        let borrowed = Counted::new(raw(1, 2));
        macro_rules! once {
            ($counted:ident => $source:expr) => {
                assert_eq!(refield!(Target { ..$source }), Target { a: 1, b: 2 });
                assert_eq!($counted.1.take(), 1);
                let three = refield!(Three { $source.., c: 3 });
                assert_eq!((three.a, three.b, three.c), (1, 2, 3));
                assert_eq!($counted.1.take(), 1);
                // The operation has already run when `a` is evaluated, even if no field is read
                // from its result.
                let target = refield!(Target { $source.., a: $counted.1.get() as u8, b: 4 });
                assert_eq!(target, Target { a: 1, b: 4 });
                assert_eq!($counted.1.take(), 1);
            };
        }
        once!(copied => copied[0]);
        once!(copied => &copied[0]);
        once!(copied => *copied);
        once!(borrowed => &borrowed[0]);
        once!(borrowed => &*borrowed);
        once!(borrowed => &borrowed as &Raw);
        once!(borrowed => { let raw: &Raw = &borrowed; raw });
    }

    #[test]
    fn a_name_is_dereferenced_by_every_field_that_is_read() {
        let raw = Counted::new(raw(1, 2));
        assert_eq!(refield!(Target { ..raw }), Target { a: 1, b: 2 });
        assert_eq!(raw.1.take(), 2);
        assert_eq!(refield!(Target { a: 3, ..raw }), Target { a: 3, b: 2 });
        assert_eq!(raw.1.take(), 1);
        assert_eq!(
            refield!(Target { a: 3, b: 4, ..raw }),
            Target { a: 3, b: 4 }
        );
        assert_eq!(raw.1.take(), 0);

        let shared = Rc::new(self::raw(1, 2));
        assert_eq!(refield!(Target { a: 3, ..shared }), Target { a: 3, b: 2 });
    }

    thread_local!(static DROPS: Events = const { Events::new(Vec::new()) });

    struct Dropped {
        a: u8,
        b: u8,
        log: &'static EventLog,
    }

    impl Drop for Dropped {
        fn drop(&mut self) {
            record(self.log, "drop");
        }
    }

    const DROPPED: Dropped = Dropped {
        a: 1,
        b: 2,
        log: &DROPS,
    };

    #[test]
    fn a_constant_is_a_new_value_wherever_it_is_named() {
        DROPS.take();
        let pair = Target { a: 1, b: 2 };
        assert_eq!(refield!(Target { ..DROPPED }), pair);
        assert_eq!(DROPS.take(), ["drop"; 2]);
        assert_eq!(refield!(Target { ..self::DROPPED }), pair);
        assert_eq!(DROPS.take(), ["drop"; 2]);
        // `{ DROPPED }` is a value, so there is only one.
        assert_eq!(refield!(Target { ..{ DROPPED } }), pair);
        assert_eq!(DROPS.take(), ["drop"]);
        let target = refield!(Target { { DROPPED }.., b: 0 });
        assert_eq!(target, Target { a: 1, b: 0 });
        assert_eq!(DROPS.take(), ["drop"]);
    }

    #[test]
    fn an_element_is_read_before_the_written_fields() {
        let mut raws = vec![raw(1, 2), raw(3, 4)];
        assert_eq!(refield!(Target { ..&raws[1] }), Target { a: 3, b: 4 });
        let target = refield!(Target { &raws[1].., b: raws.pop().unwrap().b + 1 });
        assert_eq!(target, Target { a: 3, b: 5 });
        // The field `a` is copied before `b` changes it.
        let mut pairs = [Pair { a: 1, b: 2 }];
        let target = refield!(Target { pairs[0].., b: { pairs[0].a = 9; pairs[0].a } });
        assert_eq!(target, Target { a: 1, b: 9 });
        assert_eq!(refield!(Target { ..pairs[0] }), Target { a: 9, b: 2 });

        let by_name = HashMap::from([(String::from("key"), raw(7, 8))]);
        let target = refield!(Target { &by_name["key"].., a: 0 });
        assert_eq!(target, Target { a: 0, b: 8 });
        // The element of an array can be a reference to the source, or a box.
        let boxed = [Box::new(raw(1, 2))];
        let borrowed = [&*boxed[0]];
        assert_eq!(refield!(Target { ..borrowed[0] }), Target { a: 1, b: 2 });
        assert_eq!(refield!(Target { ..&boxed[0] }), Target { a: 1, b: 2 });
    }

    /// The fields of a packed struct can be at any address, so it is an error to create a
    /// reference to them.
    #[repr(C, packed)]
    struct Packet {
        tag: u8,
        wide: WidePair,
        pairs: [WidePair; 2],
    }

    #[derive(Clone, Copy)]
    struct WidePair {
        a: u32,
        b: u32,
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Wide {
        a: u32,
        b: u32,
    }

    #[test]
    fn a_packed_struct_is_read_without_a_reference() {
        let packet = Packet {
            tag: 1,
            wide: WidePair { a: 5, b: 6 },
            pairs: [WidePair { a: 1, b: 2 }, WidePair { a: 3, b: 4 }],
        };
        let last = usize::from(packet.tag);
        let wide = |a, b| Wide { a, b };
        assert_eq!(refield!(Wide { ..packet.wide }), wide(5, 6));
        let target = refield!(Wide {
            a: 0,
            ..packet.wide
        });
        assert_eq!(target, wide(0, 6));
        assert_eq!(refield!(Wide { ..packet.pairs[0] }), wide(1, 2));
        assert_eq!(refield!(Wide { packet.pairs[last].., b: 0 }), wide(3, 0));
    }

    #[test]
    fn every_kind_of_source_can_be_read_in_const_and_from_a_mutable_static() {
        const NAME: Target = refield!(Target {
            a: 0,
            ..config::RAW
        });
        const fn element(index: usize) -> Target {
            refield!(Target { &config::RAWS[index].., b: 0 })
        }
        const ELEMENT: Target = element(1);
        assert_eq!(
            (NAME, ELEMENT),
            (Target { a: 0, b: 2 }, Target { a: 3, b: 0 })
        );

        static mut SHARED: [Pair; 2] = [Pair { a: 1, b: 2 }, Pair { a: 3, b: 4 }];
        static mut ALONE: Pair = Pair { a: 1, b: 2 };
        let index = 1;
        // SAFETY: only this code uses the two statics.
        let (element, name) = unsafe {
            (
                refield!(Target { SHARED[index].., b: 0 }),
                refield!(Target { a: 0, ..ALONE }),
            )
        };
        assert_eq!((element, name), (ELEMENT, NAME));
    }

    #[test]
    fn a_missing_element_panics_before_the_written_fields() {
        thread_local!(static WRITTEN: Events = const { Events::new(Vec::new()) });
        let pairs: [Pair; 0] = [];
        let index = pairs.len();
        let result = std::panic::catch_unwind(
            || refield!(Target { pairs[index].., a: { record(&WRITTEN, "written"); 0 } }),
        );
        assert!(result.is_err());
        assert_eq!(WRITTEN.take(), [""; 0]);
    }

    #[test]
    fn cfg_does_not_change_how_a_name_is_read() {
        let boxed = Box::new(named("cfg"));
        let target = refield!(Named {
            #[cfg(any())]
            a: 9,
            ..boxed
        });
        assert_eq!((target.a, &*target.name, &*boxed.rest), (1, "cfg", "rest"));
    }
}
