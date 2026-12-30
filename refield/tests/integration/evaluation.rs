//! The order in which fields and sources are evaluated and dropped.

use super::*;

struct DropTracker {
    label: &'static str,
    log: Rc<RefCell<Vec<&'static str>>>,
}

impl Drop for DropTracker {
    fn drop(&mut self) {
        self.log.borrow_mut().push(self.label);
    }
}

#[allow(dead_code)]
struct OrderRaw {
    a: i32,
    b: i32,
    c: i32,
    _guard: DropTracker,
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct OrderTarget {
    b: i32,
    a: i32,
    c: i32,
}

#[test]
fn evaluation_and_drop_order_for_place_and_value_rest_expressions() {
    let log = Rc::new(RefCell::new(Vec::new()));

    let make_raw = || {
        log.borrow_mut().push("make_raw");
        OrderRaw {
            a: 1,
            b: 2,
            c: 3,
            _guard: DropTracker {
                label: "drop_guard",
                log: log.clone(),
            },
        }
    };

    // A value that is written first:
    //
    // 1. `make_raw()` is evaluated once, before everything else.
    // 2. The field `c`, which is not written, is moved out of it.
    // 3. `a` and `b` are evaluated, in the order in which they are written. 4. `_guard`, which
    //    is left in the source, is dropped at the end of the construction.
    let target = refield!(OrderTarget {
        make_raw()..,
        a: {
            log.borrow_mut().push("eval_a");
            10
        },
        b: {
            log.borrow_mut().push("eval_b");
            20
        },
    });
    log.borrow_mut().push("after_refield");

    assert_eq!(target, OrderTarget { b: 20, a: 10, c: 3 });
    assert_eq!(
        *log.borrow(),
        vec![
            "make_raw",
            "eval_a",
            "eval_b",
            "drop_guard",
            "after_refield"
        ]
    );

    // Every field is written. The source is still evaluated once, before the fields.
    log.borrow_mut().clear();
    let target_all = refield!(OrderTarget {
        make_raw()..,
        a: {
            log.borrow_mut().push("eval_a");
            100
        },
        b: {
            log.borrow_mut().push("eval_b");
            200
        },
        c: {
            log.borrow_mut().push("eval_c");
            300
        },
    });
    assert_eq!(
        target_all,
        OrderTarget {
            b: 200,
            a: 100,
            c: 300
        }
    );
    assert_eq!(
        *log.borrow(),
        vec!["make_raw", "eval_a", "eval_b", "eval_c", "drop_guard"]
    );
}

// A default cannot use local variables of a test, so the list has to be a static.
thread_local!(static LOG: Events = const { Events::new(Vec::new()) });

struct EventGuard(&'static EventLog);

impl Drop for EventGuard {
    fn drop(&mut self) {
        record(self.0, "drop raw");
    }
}

#[allow(dead_code)]
struct DeferredRaw {
    a: i32,
    b: i32,
    _guard: EventGuard,
}

fn make_raw(log: &'static EventLog) -> DeferredRaw {
    record(log, "make_raw");
    DeferredRaw {
        a: 1,
        b: 2,
        _guard: EventGuard(log),
    }
}

fn make_default(log: &'static EventLog) -> i32 {
    record(log, "make_default");
    7
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct DeferredTarget {
    a: i32,
    b: i32,
    #[refield(default = make_default(&LOG))]
    c: i32,
}

#[test]
fn value_rest_is_dropped_after_defaults_run() {
    LOG.take();

    // No field is read from the source. It is evaluated first all the same, and dropped after
    // all fields have been evaluated, also after the default of `c`.
    let target = refield!(DeferredTarget {
        make_raw(&LOG)..,
        a: {
            record(&LOG, "explicit field");
            10
        },
        b: 20,
        c: _,
    });

    assert_eq!(target, DeferredTarget { a: 10, b: 20, c: 7 });
    assert_eq!(
        LOG.take(),
        vec!["make_raw", "explicit field", "make_default", "drop raw"]
    );
}

#[test]
fn value_rest_with_attributes_keeps_evaluation_and_drop_order() {
    LOG.take();

    let target = refield!(DeferredTarget {
        make_raw(&LOG)..,
        #[cfg(all())]
        a: {
            record(&LOG, "explicit field");
            10
        },
        b: 20,
        c: _,
    });

    assert_eq!(target, DeferredTarget { a: 10, b: 20, c: 7 });
    assert_eq!(
        LOG.take(),
        vec!["make_raw", "explicit field", "make_default", "drop raw"]
    );
}

// ---------------------------------------------------------------------------
// The source is read where it is written
// ---------------------------------------------------------------------------

mod source_position {
    use super::*;

    thread_local!(static READS: Events = const { Events::new(Vec::new()) });

    #[allow(dead_code)]
    struct Raw {
        auto: i32,
        written: NonClone,
        spare: NonClone,
    }

    /// Notes "auto" each time that a field of the source is read.
    struct Recorded(Raw);

    impl Deref for Recorded {
        type Target = Raw;

        fn deref(&self) -> &Raw {
            record(&READS, "auto");
            &self.0
        }
    }

    fn recorded() -> Recorded {
        record(&READS, "source");
        Recorded(Raw {
            auto: 1,
            written: NonClone("written".into()),
            spare: NonClone("spare".into()),
        })
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Target {
        auto: i32,
        written: NonClone,
    }

    fn written(value: &'static str) -> NonClone {
        record(&READS, "written");
        NonClone(value.into())
    }

    #[test]
    fn a_source_is_read_where_it_is_written() {
        READS.take();
        let place = recorded();
        let front = refield!(Target { place.., written: written("front") });
        let place = recorded();
        let back = refield!(Target {
            written: written("back"),
            ..place
        });
        let value = refield!(Target { recorded().., written: written("value") });

        assert_eq!(front.written, NonClone("front".into()));
        assert_eq!(back.written, NonClone("back".into()));
        assert_eq!(value.written, NonClone("value".into()));
        assert_eq!(
            READS.take(),
            [
                "source", "auto", "written", // `place..`
                "source", "written", "auto", // `..place`
                "source", "auto", "written", // `recorded()..`
            ]
        );
    }

    #[test]
    fn a_front_place_keeps_its_unread_fields() {
        let raw = Raw {
            auto: 1,
            written: NonClone("from raw".into()),
            spare: NonClone("spare".into()),
        };
        // `raw.auto` is moved out first. The written field can still move `raw.written`, and
        // `raw.spare` stays in `raw`.
        let target = refield!(Target { raw.., written: raw.written });
        assert_eq!(
            target,
            Target {
                auto: 1,
                written: NonClone("from raw".into()),
            }
        );
        assert_eq!(raw.spare, NonClone("spare".into()));
    }

    #[test]
    fn a_back_place_lets_written_fields_borrow_the_whole_source() {
        fn describe(raw: &Raw) -> NonClone {
            NonClone(format!("{}+{}", raw.written.0, raw.spare.0))
        }
        let raw = Raw {
            auto: 2,
            written: NonClone("w".into()),
            spare: NonClone("s".into()),
        };
        // The written field borrows `raw` only until `..raw` reads `raw.auto`.
        let target = refield!(Target {
            written: describe(&raw),
            ..raw
        });
        assert_eq!(target.written, NonClone("w+s".into()));
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Borrowed<'a> {
        auto: i32,
        text: &'a str,
        last: &'a str,
    }

    #[allow(dead_code)]
    struct BorrowedRaw {
        auto: i32,
        text: &'static str,
        last: &'static str,
    }

    fn borrowed_raw() -> BorrowedRaw {
        BorrowedRaw {
            auto: 3,
            text: "raw",
            last: "raw",
        }
    }

    #[test]
    fn written_temporaries_are_extended_like_in_a_native_literal() {
        // The value is bound by a `let`. The temporaries in the written fields live as long as
        // the variable, wherever the source is written.
        let place = borrowed_raw();
        let front_place = refield!(Borrowed { place.., text: &String::from("a"), last: "x" });
        let place = borrowed_raw();
        let back_place = refield!(Borrowed {
            text: &String::from("b"),
            last: "x",
            ..place
        });
        let front_value =
            refield!(Borrowed { borrowed_raw().., text: &String::from("c"), last: "x" });
        assert_eq!(
            (front_place.text, back_place.text, front_value.text),
            ("a", "b", "c")
        );

        // The value is used in the same statement, so the temporaries live to its end.
        let place = borrowed_raw();
        assert_eq!(
            refield!(Borrowed { place.., text: &String::from("d"), last: "x" }).text,
            "d"
        );
        let place = borrowed_raw();
        assert_eq!(
            refield!(Borrowed {
                text: &String::from("e"),
                last: "x",
                ..place
            })
            .text,
            "e"
        );
        assert_eq!(
            refield!(Borrowed { borrowed_raw().., text: &String::from("f"), last: "x" }).text,
            "f"
        );
    }

    #[test]
    fn every_written_field_stays_native_when_all_fields_are_written() {
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        fn counted() -> BorrowedRaw {
            CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            borrowed_raw()
        }

        // Every field is written, and the last one borrows a temporary. It lives as long as the
        // variable.
        let target = refield!(Borrowed {
            counted()..,
            auto: 4,
            text: &String::from("first"),
            last: &String::from("last"),
        });
        assert_eq!(
            (target.auto, target.text, target.last),
            (4, "first", "last")
        );
        assert_eq!(CALLS.load(std::sync::atomic::Ordering::SeqCst), 1);

        // The same with a name as the source, and if the value is used in the same statement.
        let place = borrowed_raw();
        let target = refield!(Borrowed {
            auto: 4,
            text: &String::from("first"),
            last: &String::from("last"),
            ..place
        });
        assert_eq!((target.text, target.last), ("first", "last"));
        assert_eq!(
            refield!(Borrowed { borrowed_raw().., auto: 4, text: "x", last: &String::from("last") })
                .last,
            "last"
        );
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct ConstPair {
        a: i32,
        b: i32,
    }

    struct ConstPairRaw {
        a: i32,
        b: i32,
    }

    const fn make_const_pair_raw() -> ConstPairRaw {
        ConstPairRaw { a: 1, b: 2 }
    }

    const fn build_front_place(raw: ConstPairRaw) -> ConstPair {
        refield!(ConstPair { raw.., a: raw.a + 10 })
    }

    const fn build_front_value() -> ConstPair {
        refield!(ConstPair { make_const_pair_raw().., a: 20 })
    }

    #[test]
    fn front_sources_work_in_const_fn() {
        const PLACE: ConstPair = build_front_place(ConstPairRaw { a: 5, b: 6 });
        const VALUE: ConstPair = build_front_value();
        assert_eq!(PLACE, ConstPair { a: 15, b: 6 });
        assert_eq!(VALUE, ConstPair { a: 20, b: 2 });
    }

    fn parse_front(text: &str, port: &str) -> Result<ConstPair, core::num::ParseIntError> {
        Ok(refield!(ConstPair {
            ConstPairRaw { a: text.parse()?, b: 0 }..,
            b: port.parse()?,
        }))
    }

    async fn ready<T>(value: T) -> T {
        value
    }

    async fn build_async() -> ConstPair {
        refield!(ConstPair {
            ready(ConstPairRaw { a: 1, b: 2 }).await..,
            b: ready(30).await,
        })
    }

    fn return_early(raw: ConstPairRaw, stop: bool) -> ConstPair {
        let zero = ConstPair { a: 0, b: 0 };
        refield!(ConstPair { raw.., b: if stop { return zero } else { 5 } })
    }

    fn first_over(limit: i32) -> ConstPair {
        let mut n = 0;
        loop {
            n += 1;
            let raw = ConstPairRaw { a: n, b: 0 };
            let _ = refield!(ConstPair {
                raw..,
                b: if n > limit { break ConstPair { a: n, b: 1 } } else { n },
            });
        }
    }

    /// Only the first field can be sent to another thread.
    #[derive(Refield)]
    struct Local {
        a: i32,
        #[refield(default = Rc::new(7))]
        b: Rc<i32>,
    }

    /// The default of `b` is evaluated after `a`, so there is no `Rc` during the `await`.
    async fn local_after_await() -> i32 {
        let local = refield!(Local { a: ready(1).await });
        local.a + *local.b
    }

    #[test]
    fn front_sources_keep_control_flow() {
        assert_eq!(parse_front("7", "8"), Ok(ConstPair { a: 7, b: 8 }));
        assert!(parse_front("x", "8").is_err());
        assert!(parse_front("7", "x").is_err());

        let raw = || ConstPairRaw { a: 1, b: 2 };
        assert_eq!(return_early(raw(), true), ConstPair { a: 0, b: 0 });
        assert_eq!(return_early(raw(), false), ConstPair { a: 1, b: 5 });
        assert_eq!(first_over(2), ConstPair { a: 3, b: 1 });

        fn assert_send<T: Send>(value: T) -> T {
            value
        }
        let target = block_on(assert_send(build_async()));
        assert_eq!(target, ConstPair { a: 1, b: 30 });
        assert_eq!(block_on(assert_send(local_after_await())), 8);
    }
}

// ---------------------------------------------------------------------------
// A temporary that implements `Deref`
// ---------------------------------------------------------------------------

// Notes each call of `Deref`. The test checks that each `Deref` runs once, before every field.
struct DerefLogWrapper {
    raw: DerefRaw,
}

impl Deref for DerefLogWrapper {
    type Target = DerefRaw;

    fn deref(&self) -> &Self::Target {
        record(&DEREF_LOG, "deref inner");
        &self.raw
    }
}

struct OuterLogWrapper {
    inner: DerefLogWrapper,
    _guard: DropLogger,
}

impl Deref for OuterLogWrapper {
    type Target = DerefLogWrapper;

    fn deref(&self) -> &Self::Target {
        record(&DEREF_LOG, "deref outer");
        &self.inner
    }
}

// An implementation of `Deref` and a default cannot use local variables of a test, so these
// lists are statics.
thread_local!(static DEREF_LOG: Events = const { Events::new(Vec::new()) });
thread_local!(static PANIC_LOG: Events = const { Events::new(Vec::new()) });

fn make_outer_wrapper() -> OuterLogWrapper {
    record(&DEREF_LOG, "make_wrapper");
    OuterLogWrapper {
        inner: DerefLogWrapper {
            raw: DerefRaw {
                a: 0,
                b: 20,
                unused: "factory".into(),
            },
        },
        _guard: DropLogger {
            label: "drop wrapper",
            log: &DEREF_LOG,
        },
    }
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct FactoryTarget {
    a: i32,
    b: i32,
}

#[test]
fn temporary_wrapper_from_factory_is_pinned_for_the_whole_call() {
    DEREF_LOG.take();
    let target = refield!(FactoryTarget {
        // The temporary lives to the end of the construction, so the automatic fields can be
        // read from it, and it is dropped after the written field has been evaluated.
        &make_outer_wrapper() as &DerefRaw..,
        a: {
            record(&DEREF_LOG, "explicit a");
            99
        },
    });
    record(&DEREF_LOG, "after refield");

    assert_eq!(target, FactoryTarget { a: 99, b: 20 });
    assert_eq!(
        recorded_events(&DEREF_LOG),
        [
            "make_wrapper",
            "deref outer",
            "deref inner",
            "explicit a",
            "drop wrapper",
            "after refield",
        ]
    );
}

// ---------------------------------------------------------------------------
// Drop order when a default panics
// ---------------------------------------------------------------------------

#[allow(dead_code)]
struct PanicRaw {
    a: DropLogger,
    spare: DropLogger,
    b: DropLogger,
}

#[allow(dead_code)]
#[derive(Refield)]
struct PanicTarget {
    a: DropLogger,
    #[refield(default = panic!("no value for b"))]
    b: DropLogger,
}

// This is a function because a closure would not take all of `raw`. Since Rust 2021, a closure
// only captures the fields that it uses, so `spare` would be dropped outside of the closure.
fn build_panicking(raw: PanicRaw) {
    let _ = refield!(PanicTarget { raw.., b: _ });
}

#[test]
fn a_panicking_default_keeps_remaining_fields_in_declaration_order() {
    PANIC_LOG.take();
    let raw = PanicRaw {
        a: DropLogger {
            label: "a",
            log: &PANIC_LOG,
        },
        spare: DropLogger {
            label: "spare",
            log: &PANIC_LOG,
        },
        b: DropLogger {
            label: "b",
            log: &PANIC_LOG,
        },
    };

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build_panicking(raw)));
    assert!(result.is_err());

    // `a` has been moved out of `raw`, and is dropped first. `spare` and `b` are still in
    // `raw`, and are dropped in the order of the struct.
    assert_eq!(recorded_events(&PANIC_LOG), ["a", "spare", "b"]);
}

// ---------------------------------------------------------------------------
// What is dropped if a written field or the source panics or returns early
// ---------------------------------------------------------------------------

mod failure_cleanup {
    use refield::{Refield, refield};
    use std::cell::RefCell;

    thread_local! {
        static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    fn note(event: &'static str) {
        LOG.with(|log| log.borrow_mut().push(event));
    }

    fn take_log() -> Vec<&'static str> {
        LOG.with(|log| log.borrow_mut().drain(..).collect())
    }

    struct D(&'static str);

    impl Drop for D {
        fn drop(&mut self) {
            note(self.0);
        }
    }

    #[allow(dead_code)]
    struct Raw {
        a: D,
        b: D,
        spare: D,
    }

    fn raw() -> Raw {
        note("source");
        Raw {
            a: D("drop a"),
            b: D("drop b"),
            spare: D("drop spare"),
        }
    }

    fn fail_raw() -> Result<Raw, ()> {
        note("source fails");
        Err(())
    }

    #[allow(dead_code)]
    #[derive(Refield)]
    struct Target {
        a: D,
        b: D,
        x: D,
        y: D,
    }

    impl Drop for Target {
        fn drop(&mut self) {
            note("drop Target");
        }
    }

    fn written(event: &'static str, drop: &'static str) -> D {
        note(event);
        D(drop)
    }

    fn boom() -> D {
        note("written y panics");
        panic!("written field panics")
    }

    fn early() -> Result<D, ()> {
        note("written y returns early");
        Err(())
    }

    // This is a function because a closure would only capture the fields of the source that it
    // uses, and not the whole source.
    fn back_place_with_a_panicking_field(place: Raw) -> Target {
        refield!(Target {
            x: written("written x", "drop x"),
            y: boom(),
            ..place
        })
    }

    fn question_mark_in_written_field() -> Result<Target, ()> {
        Ok(refield!(Target { raw().., x: written("written x", "drop x"), y: early()? }))
    }

    fn question_mark_in_source() -> Result<Target, ()> {
        Ok(refield!(Target {
            fail_raw()?..,
            x: written("written x", "drop x"),
            y: written("written y", "drop y"),
        }))
    }

    fn question_mark_in_source_with_every_field_written() -> Result<Copyable, ()> {
        Ok(refield!(Copyable { fail_raw()?.., n: 1 }))
    }

    #[allow(dead_code)]
    #[derive(Refield)]
    struct Copyable {
        n: u8,
    }

    #[test]
    fn a_failing_written_field_drops_what_was_evaluated_in_reverse() {
        take_log();
        // The source is a value that is written first. Its fields `a` and `b` have already been
        // moved out of it, so they are dropped after `x`, in reverse order. `spare` is still in
        // the source.
        let result = std::panic::catch_unwind(
            || refield!(Target { raw().., x: written("written x", "drop x"), y: boom() }),
        );
        assert!(result.is_err());
        assert_eq!(
            take_log(),
            [
                "source",
                "written x",
                "written y panics",
                "drop x",
                "drop b",
                "drop a",
                "drop spare",
            ]
        );

        assert!(question_mark_in_written_field().is_err());
        assert_eq!(
            take_log(),
            [
                "source",
                "written x",
                "written y returns early",
                "drop x",
                "drop b",
                "drop a",
                "drop spare",
            ]
        );

        // The source is a name that is written last. Nothing has been moved out of it, so all
        // of its fields are dropped after `x`, in the order of the struct.
        let result = std::panic::catch_unwind(|| back_place_with_a_panicking_field(raw()));
        assert!(result.is_err());
        assert_eq!(
            take_log(),
            [
                "source",
                "written x",
                "written y panics",
                "drop x",
                "drop a",
                "drop b",
                "drop spare",
            ]
        );
    }

    #[test]
    fn a_failing_source_evaluates_and_builds_nothing() {
        take_log();
        assert!(question_mark_in_source().is_err());
        assert_eq!(take_log(), ["source fails"]);
        assert!(question_mark_in_source_with_every_field_written().is_err());
        assert_eq!(take_log(), ["source fails"]);
    }
}

/// If a future is dropped while a construction in it waits, the same values are dropped as with
/// a struct literal, in the same order.
mod cancellation {
    use super::{DropLogger, Events};
    use refield::{Refield, refield};
    use std::future::{Future, pending};
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    thread_local!(static LOG: Events = const { Events::new(Vec::new()) });

    fn labeled(label: &'static str) -> DropLogger {
        DropLogger { label, log: &LOG }
    }

    #[allow(dead_code)]
    struct Raw {
        a: DropLogger,
        b: DropLogger,
        c: DropLogger,
        spare: DropLogger,
    }

    fn raw() -> Raw {
        Raw {
            a: labeled("raw.a"),
            b: labeled("raw.b"),
            c: labeled("raw.c"),
            spare: labeled("raw.spare"),
        }
    }

    #[allow(dead_code)]
    #[derive(Refield)]
    struct Target {
        a: DropLogger,
        b: DropLogger,
        c: DropLogger,
    }

    /// Polls `future` once, drops it, and returns what was dropped.
    fn cancelled(future: impl Future<Output = Target>) -> Vec<&'static str> {
        LOG.take();
        {
            let mut future = pin!(future);
            let poll = future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()));
            assert!(matches!(poll, Poll::Pending));
            assert!(LOG.with_borrow(Vec::is_empty), "nothing is dropped early");
        }
        LOG.take()
    }

    #[test]
    fn a_cancelled_construction_drops_the_same_as_a_native_one() {
        let native = cancelled(async {
            let raw = raw();
            Target {
                a: labeled("a"),
                b: pending().await,
                c: raw.c,
            }
        });
        let place = cancelled(async {
            let raw = raw();
            refield!(Target {
                a: labeled("a"),
                b: pending().await,
                ..raw
            })
        });
        assert_eq!(place, native);

        // The source is written first. This is like a struct literal in which `c` is the first
        // field.
        let native = cancelled(async {
            let raw = raw();
            Target {
                c: raw.c,
                a: labeled("a"),
                b: pending().await,
            }
        });
        let value = cancelled(async {
            refield!(Target {
                raw()..,
                a: labeled("a"),
                b: pending().await,
            })
        });
        assert_eq!(value, native);
        for label in ["a", "raw.a", "raw.b", "raw.c", "raw.spare"] {
            assert_eq!(value.iter().filter(|event| **event == label).count(), 1);
        }
    }
}

// ---------------------------------------------------------------------------
// How long temporaries live in the source and in fields with attributes
// ---------------------------------------------------------------------------

mod borrowed_sources_and_prepared_temporaries {
    use super::*;

    #[derive(Clone, Copy)]
    struct Raw {
        id: u32,
        text: &'static str,
    }

    #[derive(Refield)]
    struct View<'a> {
        id: u32,
        text: &'a str,
    }

    fn raw() -> Raw {
        Raw { id: 1, text: "raw" }
    }

    macro_rules! borrowed_raw {
        () => {{ &raw() }};
    }

    #[test]
    fn a_value_source_may_borrow_a_temporary() {
        // The temporary lives to the end of the construction, whether the source is `&raw()`, a
        // block with it, or a macro that expands to it.
        let bare = refield!(View { &raw().., text: "bare" });
        let block = refield!(View { { &raw() }.., text: "block" });
        let from_macro = refield!(View { borrowed_raw!().., text: "macro" });
        assert_eq!((bare.id, block.id, from_macro.id), (1, 1, 1));
    }

    #[test]
    fn attributed_written_fields_keep_their_temporaries() {
        // With an attribute on a field, the temporaries in the source and in the fields live as
        // long as without it.
        let target = refield!(View { { &raw() }.., #[cfg(all())] id: 7 });
        assert_eq!((target.id, target.text), (7, "raw"));

        let place = raw();
        let front_place = refield!(View { place.., #[cfg(all())] text: &String::from("a") });
        let back_place = refield!(View {
            #[cfg(all())]
            text: &String::from("b"),
            ..place
        });
        let front_value = refield!(View { raw().., #[cfg(all())] text: &String::from("c") });
        let user_block = refield!(View { raw().., #[cfg(all())] text: { &String::from("d") } });
        assert_eq!(
            (
                front_place.text,
                back_place.text,
                front_value.text,
                user_block.text
            ),
            ("a", "b", "c", "d")
        );
        assert_eq!(
            refield!(View { raw().., #[cfg(all())] text: &String::from("ee") })
                .text
                .len(),
            2
        );
    }
}
