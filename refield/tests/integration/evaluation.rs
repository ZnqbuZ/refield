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

    // A value source written first, `make_raw()..`:
    // 1. `make_raw()` is evaluated ONCE, before anything else.
    // 2. The remaining field `c` is moved out of it, then the explicit fields
    //    (`a`, then `b` in written order) are evaluated.
    // 3. Unused `_guard` is dropped at the end of the `refield!` expression.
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

    // `make_raw()..` when ALL fields are explicitly overridden (`reads_from_rest == 0`):
    // `make_raw()` must still be evaluated once, before the explicit fields.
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

// Attribute expressions resolve at the definition site, so the log has to be
// reachable from module scope to be named by `#[refield(...)]`.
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

    // Every field is written, so nothing is read from `make_raw(&LOG)..`. The
    // source is still evaluated first and stays alive until all of them have run,
    // so it is dropped only at the end of the expansion.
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
// The written source position decides when the source is read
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

    /// Records when a field behind it is read.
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
        // `raw.auto` is read first; the written field still moves `raw.written`,
        // and `raw.spare` stays in `raw`.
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
        // The borrow of `raw` ends before `..raw` reads `raw.auto`.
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
        // Held by `let` across statements: every source position extends the
        // written fields' temporaries to the enclosing block.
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

        // Consumed in the same statement: the temporaries live to its end.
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

        // The source is evaluated once, before the fields, so even the last
        // written field keeps its temporary lifetime extension.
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

    #[test]
    fn front_sources_keep_question_mark_and_await() {
        assert_eq!(parse_front("7", "8"), Ok(ConstPair { a: 7, b: 8 }));
        assert!(parse_front("x", "8").is_err());
        assert!(parse_front("7", "x").is_err());

        fn assert_send<T: Send>(value: T) -> T {
            value
        }
        let target = block_on(assert_send(build_async()));
        assert_eq!(target, ConstPair { a: 1, b: 30 });
    }
}

// ---------------------------------------------------------------------------
// Temporary wrapper from a factory: `..&make_wrapper() as &Raw`
// ---------------------------------------------------------------------------

// The wrapper records its own dereferences so the event sequence proves that
// both `Deref` layers run once, inside `refield!`, before any field.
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

// Neither a `Deref` implementation nor a default can capture a test local.
// Module-level logs carry the event sequence instead.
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
        // The cast pins the final `&DerefRaw` and Rust extends the temporary's
        // lifetime to the end of the expansion, so the wrapper stays alive
        // while the automatic fields are read and the explicit fields run.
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

// Taking `raw` by value keeps the whole struct in this frame, so unwinding
// drops its remaining fields here. Capturing it directly in the closure would
// let edition-2024 disjoint capture move `a` and `b` separately and leave
// `spare` to the caller.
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

    // `a` was already moved out for the target and drops first. The fields still
    // inside `raw` were never moved out, so they drop in `PanicRaw`'s declaration
    // order.
    assert_eq!(recorded_events(&PANIC_LOG), ["a", "spare", "b"]);
}

// ---------------------------------------------------------------------------
// Cleanup when a written field or the source fails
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

    // Taking the source by value keeps it whole in this frame: a closure
    // capturing it directly would only capture the fields it reads.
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
        // A value written first: the automatic fields were already moved out,
        // so they drop after the written field, then the source remainder.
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

        // A place written last: nothing was moved out of it yet, so the whole
        // source drops in declaration order after the written field.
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

/// Dropping a future in the middle of a construction cleans up what a native
/// literal would.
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

    /// Poll the future once, drop it, and return what was dropped.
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

        // Read first: what was moved out of the source belongs to the literal.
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
// Borrowed value sources and attributed written fields keep their
//     temporaries (Rust 2024 callers are covered by `tests/editions`)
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
        // The source is bound once, so the temporary it borrows lives as long
        // as that binding, whether the borrow is bare, in a block, or produced
        // by a macro.
        let bare = refield!(View { &raw().., text: "bare" });
        let block = refield!(View { { &raw() }.., text: "block" });
        let from_macro = refield!(View { borrowed_raw!().., text: "macro" });
        assert_eq!((bare.id, block.id, from_macro.id), (1, 1, 1));
    }

    #[test]
    fn attributed_written_fields_keep_their_temporaries() {
        // An attribute routes the construction through the `Prepare` carrier;
        // the source block and the written fields' temporaries still live as
        // they do without it.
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
