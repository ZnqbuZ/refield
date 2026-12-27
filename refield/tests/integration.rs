// `#[cfg(all())]` is deliberately used to mark an always-true candidate branch.
#![allow(clippy::non_minimal_cfg)]

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

use refield::{Refield, refield, refieldable};
use refield_test_models as models;

// ---------------------------------------------------------------------------
// 1. Partial moves, borrow-then-move, non-Clone types, and const evaluation
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
struct NonClone(String);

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

    // Move `raw.id` out BEFORE `refield!`.
    let moved_id = raw.id;

    // Inside `refield!`, consume `moved_id` AND borrow `&raw.name` and `&raw.payload`,
    // while `..raw` automatically moves `raw.name` and `raw.payload` afterward!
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

// ---------------------------------------------------------------------------
// 2. Defaults and written fields
// ---------------------------------------------------------------------------

struct RawConfig {
    origin: Option<String>,
    ttl: u32,
    zone: Vec<String>,
    raw_port: u16,
}

#[refieldable]
#[derive(Debug, PartialEq, Eq)]
struct ParsedConfig {
    origin: String,
    #[refield(default = 300)]
    ttl: u32,
    #[refield(default)]
    zones: Vec<String>,
    port: u16,
    #[refield(default = String::from("cached"))]
    cache_tag: String,
    #[refield(default)]
    hits: usize,
}

#[test]
fn a_construction_says_where_its_source_differs() {
    let raw = RawConfig {
        origin: Some("example.com.".into()),
        ttl: 300,
        zone: vec!["@ IN A 10.0.0.1".into()],
        raw_port: 5353,
    };

    let origin = raw.origin.unwrap();
    let parsed = refield!(ParsedConfig {
        origin,
        zones: raw.zone,
        port: raw.raw_port,
        cache_tag: _,
        hits: _,
        ..raw
    });

    assert_eq!(
        parsed,
        ParsedConfig {
            origin: "example.com.".into(),
            ttl: 300,
            zones: vec!["@ IN A 10.0.0.1".into()],
            port: 5353,
            cache_tag: "cached".into(),
            hits: 0,
        }
    );

    // A written value takes precedence over the default.
    let raw2 = RawConfig {
        origin: None,
        ttl: 60,
        zone: vec![],
        raw_port: 80,
    };
    let parsed2 = ParsedConfig! {
        origin: "override.test.".into(),
        zones: raw2.zone,
        port: raw2.raw_port,
        cache_tag: "custom-tag".into(),
        hits: 99,
        ..raw2
    };
    assert_eq!(parsed2.ttl, 60);
    assert!(parsed2.zones.is_empty());
    assert_eq!(parsed2.port, 80);
    assert_eq!(parsed2.cache_tag, "custom-tag");
    assert_eq!(parsed2.hits, 99);

    // Omitted fields take their defaults when there is no `..source`.
    let parsed3 = refield!(ParsedConfig {
        origin: "no-raw.test.".into(),
        zones: vec!["@ IN A 127.0.0.1".into()],
        port: 8080,
    });
    assert_eq!(parsed3.ttl, 300);
    assert_eq!(parsed3.cache_tag, "cached");
    assert_eq!(parsed3.hits, 0);
}

// ---------------------------------------------------------------------------
// 3. Tuple structs and unit structs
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
// 4. Visibility, same-module ordering, `use ... as ...`, re-exports, cross-crate
// ---------------------------------------------------------------------------

mod vis_matrix {
    use refield::{Refield, refield};

    // Call BEFORE struct definition in the same module.
    pub fn call_before_definitions() -> i32 {
        let raw = Raw { a: 1, b: 2 };
        let p = PrivStruct! { a: 10, ..raw };
        let c = refield!(CrateStruct { a: 20, ..raw });
        p.a + p.b + c.a + c.b
    }

    #[allow(dead_code)]
    #[derive(Clone, Copy)]
    pub struct Raw {
        pub a: i32,
        pub b: i32,
    }

    #[derive(Refield)]
    struct PrivStruct {
        a: i32,
        b: i32,
    }

    #[derive(Refield)]
    pub(super) struct SuperStruct {
        pub a: i32,
        pub b: i32,
    }

    #[derive(Refield)]
    pub(crate) struct CrateStruct {
        pub a: i32,
        pub b: i32,
    }

    pub mod child {
        use refield::refield;

        pub fn access_parent_private() -> i32 {
            let raw = super::Raw { a: 3, b: 4 };
            let p = refield!(super::PrivStruct { a: 30, ..raw });
            p.a + p.b
        }
    }
}

#[test]
fn visibility_and_import_renaming_and_cross_crate_work() {
    assert_eq!(vis_matrix::call_before_definitions(), 12 + 22);
    assert_eq!(vis_matrix::child::access_parent_private(), 34);

    // `pub(super)` and `pub(crate)` via `use ... as ...`
    use vis_matrix::CrateStruct as LocalCrateAlias;
    use vis_matrix::SuperStruct as LocalSuperAlias;
    let raw = vis_matrix::Raw { a: 5, b: 6 };
    let s = refield!(LocalSuperAlias { a: 50, ..raw });
    let c = refield!(LocalCrateAlias { a: 60, ..raw });
    assert_eq!((s.a, s.b, c.a, c.b), (50, 6, 60, 6));

    // Inside a function body: call before and after local struct definition
    let in_fn_val = {
        let before = refield!(FnLocal { a: 7, ..raw });
        #[derive(Refield)]
        struct FnLocal {
            a: i32,
            b: i32,
        }
        let after = FnLocal! { a: 8, ..raw };
        before.a + before.b + after.a + after.b
    };
    assert_eq!(in_fn_val, 13 + 14);

    // Cross-crate: root model, submodule model with same struct name `RootModel`,
    // private-module re-export, renamed re-export, and glob re-export.
    use models::HiddenExport as LocalHidden;
    use models::RenamedExport as DoublyRenamed;
    use models::RootModel;
    use models::glob_reexport::*;
    use models::nested::RootModel as NestedRootModel;

    let raw_rec = models::RawRecord {
        origin: Some("et.net.".into()),
        ttl: 60,
        records: vec![],
        extra_unused: 123,
    };
    let origin = raw_rec.origin.unwrap();
    let root = refield!(RootModel { origin, ..raw_rec });
    assert_eq!(
        root,
        RootModel {
            origin: "et.net.".into(),
            ttl: 60,
            records: vec![],
        }
    );

    #[allow(dead_code)]
    struct NestedRaw {
        a: i32,
        b: String,
    }
    let nraw = NestedRaw {
        a: 1,
        b: "sub".into(),
    };
    let nested_root = refield!(NestedRootModel { a: 99, ..nraw });
    assert_eq!(
        nested_root,
        NestedRootModel {
            a: 99,
            b: "sub".into(),
        }
    );

    #[allow(dead_code)]
    struct XY {
        x: i32,
        y: i32,
        left: i32,
        right: i32,
    }
    let xy = XY {
        x: 1,
        y: 2,
        left: 3,
        right: 4,
    };
    let h1 = refield!(LocalHidden { x: 10, ..xy });
    let h2 = refield!(DoublyRenamed { y: 20, ..xy });
    let g1 = refield!(GlobExport { left: 30, ..xy });
    assert_eq!(h1, models::HiddenExport { x: 10, y: 2 });
    assert_eq!(h2, models::HiddenExport { x: 1, y: 20 });
    assert_eq!(g1, models::glob_source::GlobExport { left: 30, right: 4 });
}

// ---------------------------------------------------------------------------
// 5. Generics, turbofish, `type` aliases, and `#[refieldable] impl` (`Self`)
// ---------------------------------------------------------------------------

struct GenericRaw<T> {
    first: T,
    second: String,
}

#[refieldable]
type LocalSpecialized<T> = models::nested::GenericModel<T, String>;

#[refieldable]
impl<T: From<u8>> From<GenericRaw<T>> for models::nested::GenericModel<T, String> {
    fn from(raw: GenericRaw<T>) -> Self {
        // Test both `refield!(Self { ... })` and nested `refield!(Self { ... })`
        let base = refield!(Self {
            first: T::from(10),
            tag: _,
            ..raw
        });
        refield!(Self {
            first: base.first,
            second: base.second,
            tag: base.tag + 1,
        })
    }
}

#[test]
fn generics_type_aliases_and_impl_self_work() {
    let raw = GenericRaw {
        first: 42_i32,
        second: "hello".into(),
    };
    // Both `Type<Args> { ... }` (without `::`) and `Type::<Args> { ... }` work!
    let m1 = refield!(models::nested::GenericModel < i32, String > { tag: _, ..raw });
    assert_eq!(m1.first, 42);
    assert_eq!(m1.second, "hello");
    assert_eq!(m1.tag, 99);

    let raw2 = GenericRaw {
        first: 7_i64,
        second: "world".into(),
    };
    let m2 = refield!(LocalSpecialized::<i64> { tag: _, ..raw2 });
    assert_eq!(m2.first, 7);
    assert_eq!(m2.second, "world");
    assert_eq!(m2.tag, 99);

    // Chained cross-crate type alias
    let raw3 = GenericRaw {
        first: 5_i64,
        second: "chained".into(),
    };
    let m3 = refield!(models::ChainedAlias { tag: _, ..raw3 });
    assert_eq!(m3.first, 5_i64);
    assert_eq!(m3.second, "chained");

    // Unannotated type alias using explicit `as SchemaPath`
    type UnannotatedAlias = models::nested::GenericModel<i64, String>;
    let raw4 = GenericRaw {
        first: 8_i64,
        second: "explicit-as".into(),
    };
    let m4 = refield!(UnannotatedAlias as models::nested::GenericModel { tag: _, ..raw4 });
    assert_eq!(m4.first, 8_i64);
    assert_eq!(m4.second, "explicit-as");

    // `#[refieldable] impl` with `Self`
    let raw5 = GenericRaw {
        first: 1_u16,
        second: "from-impl".into(),
    };
    let m5 = models::nested::GenericModel::<u16, String>::from(raw5);
    assert_eq!(m5.first, 10);
    assert_eq!(m5.second, "from-impl");
    assert_eq!(m5.tag, 100);
}

// ---------------------------------------------------------------------------
// 6. Strict evaluation order & drop order for place and value sources
// ---------------------------------------------------------------------------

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

/// One per thread, so tests that run at the same time do not see each other's.
type EventLog = std::thread::LocalKey<Events>;
type Events = std::cell::RefCell<Vec<&'static str>>;

// Attribute expressions resolve at the definition site, so the log has to be
// reachable from module scope to be named by `#[refield(...)]`.
thread_local!(static LOG: Events = const { Events::new(Vec::new()) });

fn record(log: &'static EventLog, event: &'static str) {
    log.with_borrow_mut(|log| log.push(event));
}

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

// ---------------------------------------------------------------------------
// 7. Conditional compilation (`#[cfg]`, `#[cfg_attr]`), deprecated, hygiene
// ---------------------------------------------------------------------------

mod reexport {
    pub use refield::*;
}

#[reexport::refieldable]
#[derive(Debug, PartialEq, Eq)]
struct CfgTarget {
    #[cfg(any())]
    #[refield(invalid_attr)]
    removed: NonExistentType,
    #[cfg_attr(all(), refield(default = 11))]
    active: i32,
    #[allow(non_snake_case)]
    __refield_source: i32,
    r#type: String,
}

#[reexport::refieldable]
#[cfg(any())]
struct RemovedStruct {
    field: NonExistentType,
}

#[reexport::refieldable]
#[cfg(any())]
type RemovedAlias = NonExistentType;

#[derive(Refield, Debug, PartialEq, Eq)]
struct DeprecatedTarget {
    #[deprecated(note = "legacy field")]
    old: i32,
    current: i32,
}

// Only a use of the struct is one, not its definition.
#[deny(deprecated)]
mod deprecated_struct {
    #[derive(refield::Refield, Debug, PartialEq, Eq)]
    #[deprecated]
    pub struct Retired {
        #[refield(default = 2)]
        pub value: u8,
    }
}

#[test]
#[allow(deprecated)]
fn a_deprecated_struct_can_be_constructed() {
    use deprecated_struct::Retired;
    struct Raw {
        value: u8,
    }
    let retired = refield!(Retired { ..Raw { value: 1 } });
    assert_eq!(retired, Retired { value: 1 });
    assert_eq!(refield!(Retired {}), Retired { value: 2 });
}

#[test]
#[deny(deprecated)]
fn cfg_deprecated_raw_idents_and_hygiene_work() {
    struct CfgRaw {
        __refield_source: i32,
        r#type: String,
    }
    let raw = CfgRaw {
        __refield_source: 22,
        r#type: "keyword".into(),
    };
    let target = reexport::refield!(CfgTarget { active: _, ..raw });
    assert_eq!(
        target,
        CfgTarget {
            active: 11,
            __refield_source: 22,
            r#type: "keyword".into(),
        }
    );

    // Automatic transfer of a `#[deprecated]` field does not trigger `deprecated` lint under `#[deny(deprecated)]`.
    #[allow(dead_code)]
    struct DepRaw {
        old: i32,
        current: i32,
    }
    let dep = refield!(DeprecatedTarget {
        DepRaw { old: 1, current: 2 }..,
        current: 5,
    });
    assert_eq!(dep.current, 5);
}

// ---------------------------------------------------------------------------
// 8. Boxed sources, shorthand fields, fully-overridden rest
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

    // The remaining fields are moved out of the box one by one, as in
    // `boxed_raw.b`, after the explicitly overridden field has been evaluated.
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

    // `a` is shorthand field init; `b` and `c` come from `..raw`.
    let target = refield!(ShorthandTarget { a, ..raw });
    assert_eq!(
        target,
        ShorthandTarget {
            a: 40,
            b: "shorthand".into(),
            c: 3,
        }
    );

    // Shorthand also works through the companion macro.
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
    // `b` and `c` are absent from the body and there is no `..source` to read them from.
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

    // No field reads the place, which still counts as used.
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
// 9. Associated types: explicit `as Schema`, `#[refieldable] impl`, alias `as`
// ---------------------------------------------------------------------------

trait ServiceTrait {
    type Config;
    fn build(raw: ServiceRaw) -> Self::Config;
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct ServiceConfig {
    port: u16,
    host: String,
}

#[derive(Clone)]
#[allow(dead_code)]
struct ServiceRaw {
    port: u16,
    host: String,
}

struct Service;

// (a) Fully qualified associated type with an explicit schema.
#[test]
fn qualified_associated_type_with_explicit_schema_works() {
    let raw = ServiceRaw {
        port: 8080,
        host: "qualified".into(),
    };
    let config: <Service as ServiceTrait>::Config = refield!(<Service as ServiceTrait>::Config as ServiceConfig {
        port: raw.port + 1,
        ..raw
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 8081,
            host: "qualified".into(),
        }
    );

    // A plain struct path also works through its companion macro.
    let raw = ServiceRaw {
        port: 9090,
        host: "companion".into(),
    };
    let config = ServiceConfig! { ..raw };
    assert_eq!(config.port, 9090);
}

// Generic functions can only construct `<T as Trait>::Assoc` when the schema is
// named explicitly; the type equality constraint makes the result coerce back.
fn build_generic<T: ServiceTrait<Config = ServiceConfig>>(raw: ServiceRaw) -> T::Config {
    refield!(<T as ServiceTrait>::Config as ServiceConfig {
        port: raw.port + 2,
        ..raw
    })
}

#[test]
fn generic_function_builds_associated_type_with_schema() {
    let config = build_generic::<Service>(ServiceRaw {
        port: 80,
        host: "generic".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 82,
            host: "generic".into(),
        }
    );
}

// (b) `#[refieldable] impl` resolves `Self::Assoc` and
// `<Self as Trait>::Assoc` from `ImplItem::Type`.
#[refieldable]
impl ServiceTrait for Service {
    type Config = ServiceConfig;

    fn build(raw: ServiceRaw) -> Self::Config {
        let base = refield!(Self::Config {
            port: raw.port + 10,
            ..raw
        });
        let qualified = refield!(<Self as ServiceTrait>::Config {
            port: base.port + 1,
            host: base.host,
        });
        refield!(Self::Config {
            port: qualified.port + 1,
            ..qualified
        })
    }
}

// `Self` does not need to be a nominal struct: associated type definitions are
// enough to make the block rewriteable.
#[refieldable]
impl ServiceTrait for () {
    type Config = ServiceConfig;

    fn build(raw: ServiceRaw) -> Self::Config {
        let base = refield!(Self::Config {
            port: raw.port + 100,
            ..raw
        });
        refield!(Self::Config {
            port: base.port + 1,
            ..base
        })
    }
}

#[test]
fn refieldable_impl_rewrites_associated_type_constructors() {
    let config = Service::build(ServiceRaw {
        port: 1,
        host: "impl".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 13,
            host: "impl".into(),
        }
    );

    let config = <() as ServiceTrait>::build(ServiceRaw {
        port: 2,
        host: "unit".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 103,
            host: "unit".into(),
        }
    );
}

// (c) `#[refieldable(as = Schema)]` binds an alias to an associated type.
#[refieldable(as = ServiceConfig)]
type ServiceConfigAlias = <Service as ServiceTrait>::Config;

#[test]
fn alias_with_as_schema_constructs_associated_type() {
    let raw = ServiceRaw {
        port: 443,
        host: "alias".into(),
    };
    let config = refield!(ServiceConfigAlias { ..raw });
    assert_eq!(
        config,
        ServiceConfig {
            port: 443,
            host: "alias".into(),
        }
    );

    let raw = ServiceRaw {
        port: 8443,
        host: "alias-companion".into(),
    };
    let config = ServiceConfigAlias! { ..raw };
    assert_eq!(
        config,
        ServiceConfig {
            port: 8443,
            host: "alias-companion".into(),
        }
    );
}

// The same machinery works for generic associated types in an impl block.
trait GenericAssoc {
    type Item<T>;
    fn build(raw: PairRaw<'_>) -> Self::Item<u8>;
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct PairTarget<T>(T, String);

struct PairRaw<'a>(u8, &'a str);

struct PairService;

#[refieldable]
impl GenericAssoc for PairService {
    type Item<T> = PairTarget<T>;

    fn build(raw: PairRaw<'_>) -> Self::Item<u8> {
        refield!(Self::Item::<u8> {
            1: raw.1.into(),
            ..raw
        })
    }
}

#[test]
fn refieldable_impl_handles_generic_associated_types() {
    let pair = PairService::build(PairRaw(3, "gat"));
    assert_eq!(pair, PairTarget(3, "gat".into()));
}

// ---------------------------------------------------------------------------
// 10. Nested `refield!` and cross-layer partial moves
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

// ---------------------------------------------------------------------------
// 11. `#[cfg]`-gated associated type definitions inside `#[refieldable] impl`
// ---------------------------------------------------------------------------

// Multiple `type Config = ...;` definitions may coexist in one `impl` block as
// long as their `#[cfg]` predicates are mutually exclusive. The rewrite keeps
// every candidate and lets cfg-stripping pick the active one; a `#[cfg(any())]`
// definition is skipped up front so its (deliberately nonexistent) type never
// reaches the companion-macro lookup.
trait CfgAssoc {
    #[allow(dead_code)]
    type Config;
    fn build(raw: ServiceRaw) -> Self::Config;
}

struct CfgService;

#[refieldable]
impl CfgAssoc for CfgService {
    #[cfg(all())]
    type Config = ServiceConfig;
    #[cfg(any())]
    type Config = NonExistentType;

    fn build(raw: ServiceRaw) -> Self::Config {
        let base = refield!(Self::Config {
            port: raw.port + 1,
            ..raw
        });
        refield!(Self::Config { ..base })
    }
}

#[test]
fn refieldable_impl_resolves_cfg_gated_associated_type() {
    let config = CfgService::build(ServiceRaw {
        port: 41,
        host: "cfg".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 42,
            host: "cfg".into(),
        }
    );
}

// A second, always-true candidate spelled with a non-trivial predicate
// (`#[cfg(not(any()))]`) is kept alongside the active one. Both the companion
// form and the qualified `refield!` form must still resolve to the active
// branch.
struct CfgServiceMulti;

#[refieldable]
impl CfgAssoc for CfgServiceMulti {
    #[cfg(not(any()))]
    type Config = ServiceConfig;
    #[cfg(any())]
    type Config = NonExistentType;

    fn build(raw: ServiceRaw) -> Self::Config {
        let _ = refield!(<Self as CfgAssoc>::Config { ..raw.clone() });
        refield!(Self::Config { ..raw })
    }
}

#[test]
fn refieldable_impl_resolves_multibranch_cfg_associated_type() {
    let config = CfgServiceMulti::build(ServiceRaw {
        port: 7,
        host: "multi".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 7,
            host: "multi".into(),
        }
    );
}

// Two candidates whose predicates are not statically decidable stay in the
// list, so the rewrite emits one `#[cfg]`-guarded branch per candidate and
// lets cfg-stripping select exactly one. The inactive branch's macro is never
// expanded, so its (deliberately nonexistent) target type is harmless.
struct CfgServiceTwoLive;

#[refieldable]
impl CfgAssoc for CfgServiceTwoLive {
    #[cfg(all())]
    type Config = ServiceConfig;
    #[cfg(not(all()))]
    type Config = NonExistentType;

    fn build(raw: ServiceRaw) -> Self::Config {
        let base = refield!(Self::Config {
            port: raw.port + 1,
            ..raw
        });
        // The path-qualified spelling shares the resolution.
        refield::refield!(<Self as CfgAssoc>::Config { ..base })
    }
}

#[test]
fn refieldable_impl_expands_two_live_cfg_candidates() {
    let config = CfgServiceTwoLive::build(ServiceRaw {
        port: 8,
        host: "two-live".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 9,
            host: "two-live".into(),
        }
    );
}

// ---------------------------------------------------------------------------
// 12. `#[refieldable] type` aliases in nested modules, renames, and chains
// ---------------------------------------------------------------------------

mod alias_scope {
    pub mod schema {
        use refield::{Refield, refieldable};

        pub struct NestedRaw {
            pub port: u16,
            pub host: String,
        }

        #[derive(Refield, Debug, PartialEq, Eq)]
        pub struct NestedConfig {
            pub port: u16,
            pub host: String,
        }

        // The alias lives in a nested module, not at the root of the crate.
        #[refieldable]
        pub type NestedAlias = NestedConfig;
    }

    pub mod chain {
        use super::schema::NestedAlias;
        use refield::refieldable;

        // The target is itself an annotated alias imported into this module;
        // its schema is captured at *this* definition site.
        #[refieldable]
        pub type ChainedAlias = NestedAlias;
    }

    pub mod alias_reexport {
        pub use super::schema::NestedAlias as ReexportedAlias;
    }
}

#[test]
fn nested_module_aliases_work_through_renames_and_chains() {
    use alias_scope::alias_reexport::ReexportedAlias;
    use alias_scope::chain::ChainedAlias;
    // The direct companion spelling expands to a struct literal that names the
    // alias defined in `schema`, and `macro_rules!` resolves that path at the
    // invocation site (the same rule as a renamed struct companion macro), so
    // the original name has to be in scope as well. `refield!` carries the
    // caller's spelling and therefore works through `Renamed` alone.
    use alias_scope::schema::NestedAlias;
    use alias_scope::schema::NestedAlias as Renamed;

    let raw = || alias_scope::schema::NestedRaw {
        port: 8080,
        host: "nested".into(),
    };

    // Renamed import through `refield!`.
    let config = refield!(Renamed { ..raw() });
    assert_eq!(
        config,
        alias_scope::schema::NestedConfig {
            port: 8080,
            host: "nested".into(),
        }
    );

    // Direct companion spelling through the renamed macro.
    let config = Renamed! { raw().., port: 9090 };
    assert_eq!(config.port, 9090);
    assert_eq!(config.host, "nested");

    // The original name still works through `refield!` as well.
    let config = refield!(NestedAlias { ..raw() });
    assert_eq!(config.port, 8080);

    // Alias chains across modules, both by short name and fully qualified.
    let config = refield!(ChainedAlias { ..raw() });
    assert_eq!(config.port, 8080);
    let config = refield!(alias_scope::chain::ChainedAlias { raw().., port: 1 });
    assert_eq!(config.port, 1);

    // A re-exported alias keeps working under the re-exported name.
    let config = refield!(ReexportedAlias { ..raw() });
    assert_eq!(config.host, "nested");
}

// ---------------------------------------------------------------------------
// 13. Schema identity: the requested type must own the schema
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct GenericInferenceConfig<T> {
    value: T,
    label: String,
}

#[allow(dead_code)]
struct GenericInferenceRaw {
    value: u32,
    label: String,
}

trait GenericInferenceService {
    type Config;
    fn build(raw: GenericInferenceRaw) -> Self::Config;
}

struct InferenceService;

#[refieldable]
impl GenericInferenceService for InferenceService {
    // The schema is specialized to `u32`; `as GenericInferenceConfig` below
    // does not repeat `<u32>`.
    type Config = GenericInferenceConfig<u32>;

    fn build(raw: GenericInferenceRaw) -> Self::Config {
        refield!(<Self as GenericInferenceService>::Config as GenericInferenceConfig {
            // `7` is only known to be `u32` through the requested type, so the
            // schema check must feed inference instead of losing it.
            value: 7,
            ..raw
        })
    }
}

#[test]
fn schema_check_preserves_generic_inference_of_the_requested_type() {
    let config = InferenceService::build(GenericInferenceRaw {
        value: 1,
        label: "inferred".into(),
    });
    assert_eq!(
        config,
        GenericInferenceConfig {
            value: 7u32,
            label: "inferred".into(),
        }
    );
    let value: u32 = config.value;
    assert_eq!(value, 7);
}

// ---------------------------------------------------------------------------
// 14. Definition-site helpers: generics, private functions, `const`, bounds
// ---------------------------------------------------------------------------

// A `default = expr` helper is defined inside `impl<T> GenericDefaultTarget<T>`,
// so `T::default()` resolves against the struct's own type parameter. The
// struct's `T: Default` bound is not needed when every path that names `T`
// carries its own bound; here the struct bound covers `T::default()`.
#[derive(Refield, Debug, PartialEq, Eq)]
struct GenericDefaultTarget<T: Default> {
    a: i32,
    #[refield(default = T::default())]
    b: T,
    #[refield(default = Vec::<T>::new())]
    c: Vec<T>,
}

struct GenericDefaultRaw {
    a: i32,
}

#[test]
fn generic_default_expressions_resolve_struct_type_parameters() {
    let target = refield!(GenericDefaultTarget::<String> {
        GenericDefaultRaw { a: 1 }..,
        b: _,
        c: _,
    });
    assert_eq!(
        target,
        GenericDefaultTarget {
            a: 1,
            b: String::new(),
            c: Vec::new(),
        }
    );

    let target = refield!(GenericDefaultTarget::<u32> {
        GenericDefaultRaw { a: 2 }..,
        b: 9,
        c: _,
    });
    assert_eq!(
        target,
        GenericDefaultTarget {
            a: 2,
            b: 9,
            c: Vec::new(),
        }
    );
}

// Custom defaults become inherent methods on the target struct, so private items
// stay reachable even when the `refield!` call is written outside the module that
// defines them.
mod private_helpers {
    use refield::Refield;

    fn fallback_port() -> u16 {
        8080
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    pub struct CrossModConfig {
        pub tag: String,
        #[refield(default = fallback_port())]
        pub port: u16,
    }
}

struct CrossModRaw {
    tag: String,
}

#[test]
fn private_helper_functions_resolve_at_the_definition_site() {
    let raw = CrossModRaw { tag: "node".into() };
    let config = refield!(private_helpers::CrossModConfig { port: _, ..raw });
    assert_eq!(
        config,
        private_helpers::CrossModConfig {
            tag: "node".into(),
            port: 8080,
        }
    );
}

// `T` has no bound on the struct itself: the default says what it needs of it, and
// only the generated helper method requires that.
#[derive(Refield, Debug, PartialEq, Eq)]
struct BoundedTarget<T> {
    #[refield(default(where T: Default { T::default() }))]
    value: T,
}

#[test]
fn per_field_bounds_are_attached_to_the_helper_method() {
    let target = refield!(BoundedTarget::<u32> {});
    assert_eq!(target, BoundedTarget { value: 0 });
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct StringLiteralDefaultTarget {
    #[refield(default = "localhost")]
    host: &'static str,
}

#[test]
fn string_literal_default_works_as_string_literal_value() {
    let target = refield!(StringLiteralDefaultTarget {});
    assert_eq!(target, StringLiteralDefaultTarget { host: "localhost" });
}

// A default that says that it is `const` can be used in a `const` item.
const fn const_double(value: u16) -> u16 {
    value * 2
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct ConstHelperTarget {
    doubled: u16,
    #[refield(default = const { const_double(2) + 1 })]
    port: u16,
}

struct ConstHelperRaw {
    doubled: u16,
}

const CONST_HELPER: ConstHelperTarget = refield!(ConstHelperTarget {
    ConstHelperRaw {
        doubled: const_double(21),
    }..,
    port: _,
});

#[test]
fn const_helpers_evaluate_in_const_contexts() {
    assert_eq!(
        CONST_HELPER,
        ConstHelperTarget {
            doubled: 42,
            port: 5,
        }
    );
}

// Each default speaks for itself: here, one of the two could not be `const`.
#[derive(Refield, Debug, PartialEq, Eq)]
struct HalfConstTarget {
    #[refield(default = const { const_double(40) })]
    port: u16,
    #[refield(default = "9".parse().unwrap())]
    retries: u16,
}

const HALF_CONST: HalfConstTarget = refield!(HalfConstTarget { retries: 1 });

#[test]
fn a_default_is_const_whatever_the_other_one_is() {
    let port = 80;
    assert_eq!(HALF_CONST, HalfConstTarget { port, retries: 1 });
    assert_eq!(
        refield!(HalfConstTarget {}),
        HalfConstTarget { port, retries: 9 }
    );
}

// A `const` block is evaluated at compile time, with the parameters of the struct
// and what the default says that it needs.
#[derive(Refield, Debug, PartialEq, Eq)]
struct AssociatedConstTarget<T> {
    #[refield(default(where T: Initial { const { T::INITIAL } }))]
    value: T,
}

trait Initial {
    const INITIAL: Self;
}

impl Initial for u8 {
    const INITIAL: Self = 7;
}

const ASSOCIATED_CONST: AssociatedConstTarget<u8> = refield!(AssociatedConstTarget {});

#[test]
fn a_const_default_can_use_a_type_parameter() {
    assert_eq!(ASSOCIATED_CONST, AssociatedConstTarget { value: 7 });
}

// Helpers are inherited through type aliases: `Alias::__refield_default_...`
// resolves to the inherent method on the aliased struct.
#[derive(Refield, Debug, PartialEq, Eq)]
struct AliasHelperTarget {
    #[refield(default = "alias".len())]
    length: usize,
}

#[refieldable]
type AliasHelper = AliasHelperTarget;

#[test]
fn helpers_resolve_through_type_aliases() {
    let target = refield!(AliasHelper {});
    assert_eq!(target, AliasHelperTarget { length: 5 });
}

// ---------------------------------------------------------------------------
// 15. Deferred context resolution: macro transparency and trait disambiguation
// ---------------------------------------------------------------------------

// `refield!` expands at its own location: the surrounding macro sees the
// original tokens, and the request reaches the `impl` context only once the
// compiler expands it. `stringify!` must therefore observe exactly what the
// user wrote — no injected `as Target` and no context-macro call.
#[derive(Refield, Debug, PartialEq, Eq)]
struct TransparentConfig {
    port: u16,
    host: String,
}

#[allow(dead_code)]
struct TransparentRaw {
    port: u16,
    host: String,
}

// A user macro that simply forwards its input back out.
macro_rules! identity_call {
    ($e:expr) => {
        $e
    };
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct TransparentServiceConfig {
    port: u16,
    host: String,
}

#[refieldable]
impl TransparentConfig {
    fn build(raw: TransparentRaw) -> (Self, &'static str, &'static str) {
        let target = refield!(Self { ..raw });
        (
            target,
            stringify!(refield!(Self { ..raw })),
            stringify!(identity_call!(refield!(Self { ..raw }))),
        )
    }
}

// `Self::Assoc` resolves through the block's own associated type, even when
// the invocation is wrapped by another macro.
#[refieldable]
impl ServiceTrait for TransparentServiceConfig {
    type Config = TransparentServiceConfig;

    fn build(raw: ServiceRaw) -> Self::Config {
        identity_call!(::refield::refield!(Self::Config { ..raw }))
    }
}

#[test]
fn refield_call_is_transparent_inside_refieldable_impl() {
    let raw = || TransparentRaw {
        port: 8080,
        host: "transparent".into(),
    };
    let (target, rendered, wrapped) = TransparentConfig::build(raw());
    assert_eq!(
        target,
        TransparentConfig {
            port: 8080,
            host: "transparent".into(),
        }
    );
    assert_eq!(rendered, "refield!(Self { ..raw })");
    assert!(!rendered.contains("__refield_self_requires_a_refieldable_impl"));
    assert!(!rendered.contains(" as "));
    assert_eq!(wrapped, "identity_call!(refield!(Self { ..raw }))");

    // The wrapped `Self::Config` invocation resolves through this block.
    let config = <TransparentServiceConfig as ServiceTrait>::build(ServiceRaw {
        port: 10,
        host: "forwarded".into(),
    });
    assert_eq!(
        config,
        TransparentServiceConfig {
            port: 10,
            host: "forwarded".into(),
        }
    );
}

// Two traits can define associated types with the same name. Resolution is
// keyed on the actual qualified trait, not just the associated type's name.
trait TraitOne {
    type Output;
    fn build_one(raw: ServiceRaw) -> Self::Output;
}

trait TraitTwo {
    #[allow(dead_code)]
    type Output;
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct OtherServiceConfig {
    port: u16,
    host: String,
}

#[allow(dead_code)]
struct MultiTraitService;

#[refieldable]
impl TraitOne for MultiTraitService {
    type Output = ServiceConfig;

    fn build_one(raw: ServiceRaw) -> Self::Output {
        // `TraitTwo::Output` has a different schema; it is named explicitly.
        let _other = refield!(<Self as TraitTwo>::Output as OtherServiceConfig {
            port: raw.port,
            host: raw.host.clone(),
        });
        // Without a schema the associated type is resolved through this
        // block's `impl TraitOne`, not by the associated type's name alone.
        refield!(<Self as TraitOne>::Output {
            port: raw.port + 1,
            ..raw
        })
    }
}

#[refieldable]
impl TraitTwo for MultiTraitService {
    type Output = OtherServiceConfig;
}

#[test]
fn qualified_associated_types_are_disambiguated_by_trait() {
    // Both traits really do have an `Output` with a different schema.
    let other: <MultiTraitService as TraitTwo>::Output = refield!(<MultiTraitService as TraitTwo>::Output as OtherServiceConfig {
        port: 7,
        host: "other".into(),
    });
    assert_eq!(
        other,
        OtherServiceConfig {
            port: 7,
            host: "other".into(),
        }
    );

    let config = MultiTraitService::build_one(ServiceRaw {
        port: 100,
        host: "multi".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 101,
            host: "multi".into(),
        }
    );
}

// `#[cfg_attr]` on an associated type is expanded by `rustc` before
// `Prepare` inspects the block, so the attribute never reaches the
// `#[refieldable]` expansion.
trait AttrAssoc {
    type Config;
    fn build(raw: ServiceRaw) -> Self::Config;
}

struct AttrService;

#[refieldable]
impl AttrAssoc for AttrService {
    #[cfg_attr(all(), allow(dead_code))]
    type Config = ServiceConfig;

    fn build(raw: ServiceRaw) -> Self::Config {
        refield!(Self::Config { ..raw })
    }
}

#[test]
fn cfg_attr_on_associated_type_survives_prepare() {
    let config = AttrService::build(ServiceRaw {
        port: 12,
        host: "attr".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 12,
            host: "attr".into(),
        }
    );
}

// ---------------------------------------------------------------------------
// 16. Renamed trait imports in `<Self as Trait>::Assoc`
// ---------------------------------------------------------------------------

// The context macro keys associated types by name only; the schema identity
// check on the requested type is what proves that `<Self as Trait>::Assoc` is
// the type this block defines. A renamed import therefore resolves the same
// way as the spelling written in the `impl` header.
use ServiceTrait as AliasedTrait;

struct RenamedTraitService;

#[refieldable]
impl ServiceTrait for RenamedTraitService {
    type Config = ServiceConfig;

    fn build(raw: ServiceRaw) -> Self::Config {
        // The header above names `ServiceTrait`; the body reaches the same
        // trait through the renamed import. Matching on the trait's spelling
        // would miss this, while the requested type is identical either way.
        let base = refield!(<Self as AliasedTrait>::Config {
            port: raw.port + 30,
            ..raw
        });
        refield!(<Self as AliasedTrait>::Config { ..base })
    }
}

#[test]
fn renamed_trait_alias_resolves_associated_type() {
    let config = RenamedTraitService::build(ServiceRaw {
        port: 20,
        host: "renamed".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 50,
            host: "renamed".into(),
        }
    );
}

// ---------------------------------------------------------------------------
// 17. Custom `Deref` wrappers: `..&wrapper as &Raw`
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
struct DerefRaw {
    a: i32,
    b: i32,
    unused: String,
}

// `Deref` alternates between two distinct `DerefRaw` values: reading one
// field per deref would produce the mixed `(1, 20)`.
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

    // `as &DerefRaw` pins the final reference, so `Deref` runs once per layer
    // instead of once per field. Without it the expansion would read `a` from
    // the first raw and `b` from the second.
    let target = refield!(DerefTarget {
        ..&outer as &DerefRaw
    });
    assert_eq!(target, DerefTarget { a: 1, b: 10 });
    assert_eq!(outer.outer_calls.get(), 1);
    assert_eq!(outer.inner.inner_calls.get(), 1);

    // The wrapper is still alive and owns its non-`Copy` field.
    assert_eq!(outer.inner.first_raw.unused, "first");
    assert_eq!(outer.inner.second_raw.unused, "second");

    // Written dereferences run once as well.
    let outer = OuterWrapper {
        inner: make_inner_wrapper(),
        outer_calls: Cell::new(0),
    };
    let target = refield!(DerefTarget { ..&**outer });
    assert_eq!(target, DerefTarget { a: 1, b: 10 });
    assert_eq!(outer.outer_calls.get(), 1);
    assert_eq!(outer.inner.inner_calls.get(), 1);

    // By its name, the wrapper is dereferenced by each field that is read, as
    // in `outer.a` and `outer.b`, so the alternating `Deref` is observable.
    let outer = OuterWrapper {
        inner: make_inner_wrapper(),
        outer_calls: Cell::new(0),
    };
    let mixed = refield!(DerefTarget { ..outer });
    assert_eq!(mixed, DerefTarget { a: 1, b: 20 });
}

// ---------------------------------------------------------------------------
// 18. Temporary wrapper from a factory: `..&make_wrapper() as &Raw`
// ---------------------------------------------------------------------------

struct DropLogger {
    label: &'static str,
    log: &'static EventLog,
}

impl Drop for DropLogger {
    fn drop(&mut self) {
        record(self.log, self.label);
    }
}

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

fn recorded_events(log: &'static EventLog) -> Vec<&'static str> {
    log.with_borrow(Vec::clone)
}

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
// 19. Drop order when a default panics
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
// 20. Cross-crate definition-site helpers and generic inference
// ---------------------------------------------------------------------------

// `default_retries` is private to `refield-test-models`; the derived helper
// method must still resolve it from this crate.
struct CrossCrateRaw<T> {
    host: String,
    retries: u8,
    payload: T,
}

#[test]
fn cross_crate_private_helpers_and_generic_defaults_resolve_at_definition_site() {
    // When fields are omitted without rest, defaults evaluate at the definition site:
    // Turbofish spelling.
    let model = refield!(models::CrossCrateModel::<Vec<u8>> {
        host: "cache.example".into(),
    });
    assert_eq!(model.host, "cache.example");
    assert_eq!(
        model.retries, 3,
        "private `default_retries` ran in its crate"
    );
    assert_eq!(model.payload, Vec::<u8>::new());

    // No turbofish: the shared `PhantomData<Self>` passed to every helper and
    // to the schema identity check infers `T` from the annotation, even though
    // the helpers themselves live in another crate.
    let raw = CrossCrateRaw {
        host: "noturbofish.example".into(),
        retries: 9,
        payload: vec![1_u8, 2],
    };
    let model: models::CrossCrateModel<Vec<u8>> = refield!(models::CrossCrateModel { ..raw });
    assert_eq!(model.host, "noturbofish.example");
    assert_eq!(model.retries, 9);
    assert_eq!(model.payload, vec![1, 2]);

    // The companion macro spelling reaches the same definition-site helpers.
    use models::CrossCrateModel;
    let model: CrossCrateModel<Vec<u8>> = CrossCrateModel! {
        host: "companion.example".into(),
        payload: Vec::<u8>::new(),
    };
    assert_eq!(model.host, "companion.example");
    assert_eq!(model.retries, 3);
}

#[test]
fn cross_crate_tuple_struct_alias_and_local_counterpart_preserve_shape() {
    #[allow(dead_code)]
    struct TupleRaw(i32, String);

    // Cross-crate alias to a tuple struct: the alias macro forwards the
    // target's tuple shape and field rules.
    let model = refield!(models::TupleModelAlias {
        TupleRaw(1, "cross-crate".into())..,
        0: 5,
    });
    assert_eq!(model, models::nested::TupleModel(5, "cross-crate".into()));

    use models::TupleModelAlias;
    let model = TupleModelAlias! {
        TupleRaw(1, "companion".into())..,
        0: 6,
    };
    assert_eq!(model, models::nested::TupleModel(6, "companion".into()));

    // Local tuple alias.
    let model = refield!(LocalTupleAlias {
        TupleRaw(1, "local".into())..,
        0: 7,
    });
    assert_eq!(model, LocalTupleAliasTarget(7, "local".into()));

    let model = LocalTupleAlias! {
        TupleRaw(1, "local-companion".into())..,
        0: 8,
    };
    assert_eq!(model, LocalTupleAliasTarget(8, "local-companion".into()));
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct LocalTupleAliasTarget(i32, String);

#[refieldable]
type LocalTupleAlias = LocalTupleAliasTarget;

// ---------------------------------------------------------------------------
// 21. A `default` is only evaluated for an omitted field
// ---------------------------------------------------------------------------

thread_local!(static LAZY_LOG: Events = const { Events::new(Vec::new()) });

#[derive(Refield, Debug, PartialEq, Eq)]
struct LazyTarget {
    #[refield(default = { record(&LAZY_LOG, "default called"); 30 })]
    value: u32,
}

struct LazyRaw {
    value: u32,
}

#[test]
fn a_default_is_only_evaluated_when_it_is_needed() {
    // With `..source`: the field is read.
    LAZY_LOG.take();
    let target = refield!(LazyTarget {
        ..LazyRaw { value: 5 }
    });
    assert_eq!(target, LazyTarget { value: 5 });
    assert!(LAZY_LOG.take().is_empty());

    // Without `..source`: the default runs.
    LAZY_LOG.take();
    let target = LazyTarget! {};
    assert_eq!(target, LazyTarget { value: 30 });
    assert_eq!(LAZY_LOG.take(), ["default called"]);

    // Explicit field: the default does not run either.
    LAZY_LOG.take();
    let target = refield!(LazyTarget {
        LazyRaw { value: 5 }..,
        value: 99,
    });
    assert_eq!(target, LazyTarget { value: 99 });
    let events = LAZY_LOG.take();
    assert!(
        events.is_empty(),
        "an explicit field bypasses the default, got {events:?}"
    );
}

// ---------------------------------------------------------------------------
// 22. `private_interfaces` / `private_bounds` under `deny`
// ---------------------------------------------------------------------------

#[deny(private_interfaces, private_bounds)]
mod private_interfaces {
    // Reachable only inside this module; the `pub(crate)` field and the
    // generated helper that mentions it are what the `deny` would flag.
    #[derive(Debug, Default, PartialEq, Eq)]
    struct PrivateFieldType(pub u8);

    // The struct-level `allow` covers the field the user declared; the helper
    // methods carry their own `#[allow(private_interfaces, private_bounds)]`
    // (asserted by `generated_helpers_allow_private_interface_lints`).
    #[allow(private_interfaces, private_bounds)]
    #[derive(refield::Refield, Debug, PartialEq, Eq)]
    pub struct PubStructWithPrivateField {
        #[refield(default = PrivateFieldType(7))]
        pub(crate) secret: PrivateFieldType,
    }

    pub fn build(secret: u8) -> PubStructWithPrivateField {
        struct Raw {
            secret: PrivateFieldType,
        }
        let secret = PrivateFieldType(secret);
        refield::refield!(PubStructWithPrivateField { ..Raw { secret } })
    }

    pub fn build_default() -> PubStructWithPrivateField {
        refield::refield!(PubStructWithPrivateField {})
    }

    pub fn value(target: &PubStructWithPrivateField) -> u8 {
        target.secret.0
    }

    pub fn build_explicit() -> PubStructWithPrivateField {
        // The caller-provided value bypasses the helper; the field type is
        // private, so this has to happen inside the module too.
        refield::refield!(PubStructWithPrivateField {
            secret: PrivateFieldType::default(),
        })
    }
}

/// Not everything that is generated has to be used. `forbid` also rejects an
/// `allow` in there.
#[forbid(unused)]
mod nothing_is_constructed {
    use refield::{Refield, refieldable};

    #[derive(Refield)]
    struct Private {
        #[refield(default = 1)]
        value: u8,
    }

    #[derive(Refield)]
    pub(crate) struct Restricted {
        pub(crate) value: u8,
    }

    #[derive(Refield)]
    pub struct Public {
        pub value: u8,
    }

    #[refieldable]
    type Alias = Private;

    #[refieldable]
    impl Private {
        fn value(&self) -> u8 {
            self.value
        }
    }

    #[test]
    fn a_struct_need_not_be_constructed_by_a_macro() {
        let private: Alias = Private { value: 1 };
        let restricted = Restricted { value: 2 };
        let public = Public { value: 3 };
        assert_eq!(private.value() + restricted.value + public.value, 6);
    }
}

/// What the struct or a field says about lints goes for its defaults as well.
#[deny(clippy::type_complexity, deprecated)]
mod lint_levels {
    use refield::{Refield, refield};
    use std::collections::HashMap;

    #[deprecated]
    fn double(value: u8) -> u8 {
        value * 2
    }

    #[deprecated]
    struct Old(u8);

    #[allow(deprecated)]
    impl Old {
        fn new(value: u8) -> Self {
            Self(value)
        }
    }

    #[derive(Refield)]
    #[allow(deprecated)]
    struct AtTheStruct {
        #[refield(default = double(1))]
        a: u8,
        #[refield(default = double(4))]
        b: u8,
    }

    #[derive(Refield)]
    struct AtTheField {
        #[refield(default = double(1))]
        #[allow(deprecated)]
        a: u8,
        // The helper's signature names the type as well.
        #[refield(default = Old::new(2))]
        #[allow(deprecated)]
        b: Old,
    }

    #[test]
    fn a_lint_can_be_allowed_at_the_struct_or_the_field() {
        let target = refield!(AtTheStruct {});
        assert_eq!((target.a, target.b), (2, 8));
        let target = refield!(AtTheField {});
        #[allow(deprecated)]
        let b = target.b.0;
        assert_eq!((target.a, b), (2, 2));
    }

    // The type is only too complex once, though the helper repeats it.
    #[derive(Refield)]
    struct Complex {
        #[refield(default = HashMap::new())]
        #[allow(clippy::type_complexity)]
        table: HashMap<String, Vec<Box<dyn Fn(&str, &[u8]) -> Result<Vec<u8>, String>>>>,
        #[refield(default = HashMap::new())]
        #[expect(clippy::type_complexity)]
        expected: HashMap<String, Vec<Box<dyn Fn(&str, &[u8]) -> Result<Vec<u8>, String>>>>,
    }

    #[test]
    fn a_complex_field_type_is_allowed_at_the_field() {
        let empty = refield!(Complex {});
        let empty = refield!(Complex { ..empty });
        assert!(empty.table.is_empty() && empty.expected.is_empty());
    }
}

#[test]
fn public_struct_with_private_field_types_stays_lint_clean() {
    assert_eq!(private_interfaces::value(&private_interfaces::build(1)), 1);
    assert_eq!(
        private_interfaces::value(&private_interfaces::build_default()),
        7
    );

    // Explicit fields still bypass the helper.
    assert_eq!(
        private_interfaces::value(&private_interfaces::build_explicit()),
        0
    );
}

// ---------------------------------------------------------------------------
// 23. `#[refieldable] impl`: `cfg_attr(..., cfg(...))`, renamed imports,
//     const contexts, closures, and nested `impl` blocks
// ---------------------------------------------------------------------------

// An active `cfg_attr` that expands to `#[cfg(any())]` is stripped by rustc
// before `Prepare` sees the block, so the deliberately nonexistent type never
// reaches schema resolution.
trait CfgAttrAssoc {
    type Config;
    fn build(raw: ServiceRaw) -> Self::Config;
}

struct CfgAttrService;

#[refieldable]
impl CfgAttrAssoc for CfgAttrService {
    #[cfg_attr(all(), cfg(any()))]
    type Config = NonExistentType;
    #[cfg_attr(all(), allow(dead_code))]
    type Config = ServiceConfig;

    fn build(raw: ServiceRaw) -> Self::Config {
        refield!(Self::Config {
            port: raw.port + 1,
            ..raw
        })
    }
}

#[test]
fn cfg_attr_cfg_any_associated_type_is_stripped_before_prepare() {
    let config = CfgAttrService::build(ServiceRaw {
        port: 30,
        host: "cfg-attr-cfg".into(),
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 31,
            host: "cfg-attr-cfg".into(),
        }
    );
}

// Renamed and absolute `refield!` spellings inside an annotated `impl` both go
// through the real proc-macro entry and then the same lexical context.
struct ImportModeRaw {
    a: i32,
    b: i32,
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct ImportModeTarget {
    a: i32,
    b: i32,
}

#[refieldable]
impl ImportModeTarget {
    fn build(raw: ImportModeRaw) -> Self {
        use refield::refield as my_refield;

        let renamed = my_refield!(Self { ..raw });
        let absolute = ::refield::refield!(Self {
            a: renamed.a + 1,
            b: renamed.b,
        });
        refield!(Self {
            a: absolute.a + 1,
            ..absolute
        })
    }
}

#[test]
fn renamed_and_absolute_macro_paths_resolve_inside_annotated_impl() {
    let target = ImportModeTarget::build(ImportModeRaw { a: 1, b: 9 });
    assert_eq!(target, ImportModeTarget { a: 3, b: 9 });
}

// The whole construction can run in an associated constant and an inline `const` block. A non-capturing
// closure coerced to `fn(Raw) -> Self` proves the expansion really is a plain
// expression with no captured state.
#[derive(Refield, Debug, PartialEq, Eq)]
struct ConstImplTarget {
    a: i32,
    b: i32,
}

struct ConstImplRaw {
    a: i32,
    b: i32,
}

#[refieldable]
impl ConstImplTarget {
    const DEFAULT: Self = refield!(Self {
        ..ConstImplRaw { a: 1, b: 2 }
    });

    fn from_inline_const() -> Self {
        const {
            refield!(Self {
                ..ConstImplRaw { a: 3, b: 4 }
            })
        }
    }

    fn from_fn_pointer(raw: ConstImplRaw) -> Self {
        let build: fn(ConstImplRaw) -> Self = |raw| refield!(Self { ..raw });
        build(raw)
    }
}

#[test]
fn associated_const_inline_const_and_fn_pointer_work_inside_annotated_impl() {
    assert_eq!(ConstImplTarget::DEFAULT, ConstImplTarget { a: 1, b: 2 });
    assert_eq!(
        ConstImplTarget::from_inline_const(),
        ConstImplTarget { a: 3, b: 4 }
    );
    assert_eq!(
        ConstImplTarget::from_fn_pointer(ConstImplRaw { a: 5, b: 6 }),
        ConstImplTarget { a: 5, b: 6 }
    );
}

// Nested `impl` blocks: a lexically nearer annotated block provides its own
// context, while an unannotated block that happens to use `Self = Outer`
// inherits the enclosing candidate and still passes the schema identity check.
#[derive(Refield, Debug, PartialEq, Eq)]
struct NestedOuterTarget {
    a: i32,
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct NestedInnerTarget {
    b: i32,
}

struct NestedOuterRaw {
    a: i32,
}

struct NestedInnerRaw {
    b: i32,
}

#[refieldable]
impl NestedOuterTarget {
    fn build(raw: NestedOuterRaw) -> (Self, NestedInnerTarget) {
        // Case 1: the inner annotated block overrides the outer context.
        #[allow(non_local_definitions)]
        #[refieldable]
        impl NestedInnerTarget {
            fn make(raw: NestedInnerRaw) -> Self {
                refield!(Self { ..raw })
            }
        }

        // Case 2: an unannotated `impl` whose `Self` is the same type as the
        // enclosing candidate; `Self` resolves through the inherited schema.
        #[allow(non_local_definitions)]
        impl NestedOuterTarget {
            fn build_inherited(raw: NestedOuterRaw) -> Self {
                refield!(Self { ..raw })
            }
        }

        let inner = NestedInnerTarget::make(NestedInnerRaw { b: 7 });
        (NestedOuterTarget::build_inherited(raw), inner)
    }
}

trait NestedHelperTrait {
    fn build_outer(raw: NestedOuterRaw) -> Self;
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct NestedTraitOuter {
    a: i32,
}

#[refieldable]
impl NestedTraitOuter {
    fn build(raw: NestedOuterRaw) -> Self {
        // An unannotated trait impl for the same `Self` type inherits the
        // outer candidate; the requested type owns the schema identity method.
        #[allow(non_local_definitions)]
        impl NestedHelperTrait for NestedTraitOuter {
            fn build_outer(raw: NestedOuterRaw) -> Self {
                refield!(Self { ..raw })
            }
        }
        NestedTraitOuter::build_outer(raw)
    }
}

#[test]
fn nested_impl_blocks_override_or_inherit_the_enclosing_context() {
    let (outer, inner) = NestedOuterTarget::build(NestedOuterRaw { a: 1 });
    assert_eq!(outer, NestedOuterTarget { a: 1 });
    assert_eq!(inner, NestedInnerTarget { b: 7 });

    assert_eq!(
        NestedTraitOuter::build(NestedOuterRaw { a: 2 }),
        NestedTraitOuter { a: 2 }
    );
}

// ---------------------------------------------------------------------------
// 24. Generic specialization through a renamed alias without the target
// ---------------------------------------------------------------------------

mod specialized_alias {
    use refield::{Refield, refieldable};

    #[derive(Refield, Debug, Clone, Copy, PartialEq, Eq)]
    pub struct GenTarget<T> {
        pub v: T,
    }

    #[refieldable]
    pub type U32Alias = GenTarget<u32>;
}

#[test]
fn renamed_alias_preserves_generic_specialization_without_target_import() {
    // `GenTarget` is deliberately NOT imported: `RenamedU32Alias` alone has to
    // supply the `u32` specialization, which also types the literal `7`.
    use specialized_alias::U32Alias as RenamedU32Alias;

    #[allow(dead_code)]
    struct Raw {
        v: u32,
    }
    let raw = Raw { v: 3 };
    let target = refield!(RenamedU32Alias { v: 7, ..raw });
    let value: u32 = target.v;
    assert_eq!(value, 7);
    assert_eq!(target, specialized_alias::GenTarget::<u32> { v: 7 });

    // The direct companion spelling is specialized the same way. Importing
    // the alias under its own name also imports its companion macro.
    use specialized_alias::U32Alias;
    let target = U32Alias! { v: 9 };
    let value: u32 = target.v;
    assert_eq!(value, 9);
}

// ---------------------------------------------------------------------------
// 25. `#[refieldable] type` aliases: conditional attributes and visibility
// ---------------------------------------------------------------------------

trait AliasAttrAssoc {
    type Config;
}

struct AliasAttrService;

impl AliasAttrAssoc for AliasAttrService {
    type Config = ServiceConfig;
}

// `cfg_attr` can conditionally apply `#[refieldable(as = ServiceConfig)]`.
#[cfg_attr(all(), refieldable(as = ServiceConfig))]
pub(crate) type CfgAttrAlias = <AliasAttrService as AliasAttrAssoc>::Config;

// Restricted visibility is inherited by the alias companion macro.
#[refieldable]
pub(crate) type RestrictedVisibilityAlias = ServiceConfig;

#[test]
fn conditional_alias_attributes_and_restricted_visibility_work() {
    let config = refield!(CfgAttrAlias {
        ..ServiceRaw {
            port: 2,
            host: "cfg".into(),
        }
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 2,
            host: "cfg".into(),
        }
    );

    let config = CfgAttrAlias! {
        ServiceRaw { port: 0, host: "companion".into() }..,
        port: 3,
    };
    assert_eq!(config.port, 3);
    assert_eq!(config.host, "companion");

    let config = refield!(RestrictedVisibilityAlias {
        ..ServiceRaw {
            port: 4,
            host: "restricted".into(),
        }
    });
    assert_eq!(
        config,
        ServiceConfig {
            port: 4,
            host: "restricted".into(),
        }
    );
}

// ---------------------------------------------------------------------------
// 26. Shared-reference sources, cast sources, and place drop timing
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

    // `(reference).a` etc. are places through a shared reference: `i32` is
    // copied, and neither `reference` nor `raw.owned` is moved.
    let target = refield!(SharedRefTarget { ..reference });
    assert_eq!(target, SharedRefTarget { a: 1, b: 2, c: 3 });
    assert_eq!(raw.owned, "kept");
    assert_eq!(reference.a, 1);

    // The same holds when the reference is itself a value expression.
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
    // `..1u8 as u16` is a legal Rust cast; the macro must treat it as a value
    // expression rather than interpreting `as` as a schema declaration.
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

    // `..raw` is a place expression: the macro reads `raw.a` directly instead
    // of moving `raw` into an internal temporary, so `spare` stays in `raw`
    // and drops when the local goes out of scope — after `"after macro"`.
    let target = refield!(SingleFieldTarget { ..raw });
    record(log, "after macro");
    drop(raw);

    assert_eq!(target, SingleFieldTarget { a: 1 });
    assert_eq!(log.take(), ["after macro", "drop spare"]);
}

// ---------------------------------------------------------------------------
// 27. Call-site local variable hygiene against macro temporaries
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

// ---------------------------------------------------------------------------
// 28. Attributes of a struct as arguments of `#[refieldable]`
// ---------------------------------------------------------------------------

#[refieldable(ref)]
#[derive(Debug, PartialEq, Eq)]
struct AttributeMacroArgsTarget<'a> {
    name: &'a str,
    ports: &'a [u16],
}

#[test]
fn struct_level_attributes_are_accepted_as_attribute_macro_arguments() {
    struct Raw {
        name: String,
        ports: Vec<u16>,
    }
    let raw = Raw {
        name: "macro".into(),
        ports: vec![80, 443],
    };
    let target = refield!(AttributeMacroArgsTarget { ..raw });
    assert_eq!((target.name, target.ports), (&*raw.name, &*raw.ports));
}

#[refieldable]
#[refield(ref)]
struct AttributedArgsTarget<'a> {
    name: &'a str,
}

#[test]
fn attributes_on_the_struct_add_to_the_arguments_of_the_attribute_macro() {
    struct Raw {
        name: String,
    }
    let raw = Raw {
        name: "borrowed".into(),
    };
    assert_eq!(refield!(AttributedArgsTarget { ..raw }).name, raw.name);
}

// ---------------------------------------------------------------------------
// 29. Block defaults
// ---------------------------------------------------------------------------

// A block default is spliced in directly, so there are no braces to flag.
#[deny(unused_braces)]
#[derive(Refield, Debug, PartialEq, Eq)]
struct BlockDefaultTarget {
    #[refield(default = { 3 + 4 })]
    value: u8,
}

#[test]
fn a_block_default_needs_no_second_pair_of_braces() {
    assert_eq!(
        refield!(BlockDefaultTarget {}),
        BlockDefaultTarget { value: 7 }
    );
}

// ---------------------------------------------------------------------------
// 30. A derive inside an annotated `impl` leaves the context of the block alone
// ---------------------------------------------------------------------------

// `refield!(Self { ... })` finds the macro that `#[refieldable] impl` defines by
// its name, so a derive in a method must not define one that shadows it.
#[derive(Refield, Debug, PartialEq, Eq)]
struct LocalDeriveOuter {
    a: i32,
}

#[allow(dead_code)]
struct LocalDeriveRaw {
    a: i32,
    b: i32,
}

trait LocalDeriveAssoc {
    type Config;
    fn build(raw: LocalDeriveRaw) -> Self::Config;
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct LocalDeriveConfig {
    a: i32,
    b: i32,
}

struct LocalDeriveService;

#[refieldable]
impl LocalDeriveOuter {
    fn make(raw: LocalDeriveRaw) -> LocalDeriveOuter {
        #[derive(Refield)]
        struct Local {
            #[allow(dead_code)]
            value: u8,
        }

        let _local = Local { value: 0 };
        refield!(Self {
            a: raw.a + 1,
            ..raw
        })
    }
}

#[refieldable]
impl LocalDeriveAssoc for LocalDeriveService {
    type Config = LocalDeriveConfig;

    fn build(raw: LocalDeriveRaw) -> Self::Config {
        #[derive(Refield)]
        struct Local {
            #[allow(dead_code)]
            value: u8,
        }

        let _local = Local { value: 1 };
        let base = refield!(Self::Config {
            b: raw.b + 1,
            ..raw
        });
        refield!(Self::Config {
            a: base.a + 1,
            ..base
        })
    }
}

#[test]
fn local_derives_do_not_shadow_the_impl_context() {
    let target = LocalDeriveOuter::make(LocalDeriveRaw { a: 1, b: 2 });
    assert_eq!(target, LocalDeriveOuter { a: 2 });

    let config = LocalDeriveService::build(LocalDeriveRaw { a: 3, b: 4 });
    assert_eq!(config, LocalDeriveConfig { a: 4, b: 5 });
}

// The names of the generated helpers start with the schema identity, so methods
// of the user can end like them.
#[derive(Refield, Debug, PartialEq, Eq)]
struct UserHelperNames {
    #[refield(default = 1)]
    a: u8,
}

impl UserHelperNames {
    fn __refield_default_a(&self) -> u8 {
        self.a + 200
    }
}

#[test]
fn user_methods_named_like_generated_helpers_do_not_collide() {
    let target = refield!(UserHelperNames {});
    assert_eq!(target.a, 1);
    assert_eq!(target.__refield_default_a(), 201);
}

// ---------------------------------------------------------------------------
// 31. `?Sized` structs derive cleanly
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct UnsizedHolder<T: ?Sized> {
    head: u8,
    // The helper returns the `T: ?Sized` itself by value. It requires `T` to be
    // `Sized`, so the attribute only says what the default needs.
    #[refield(default(where T: Default { T::default() }))]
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
// 32. The macros need no path to `refield`
// ---------------------------------------------------------------------------

#[test]
fn structs_of_a_crate_with_another_name_for_it_can_be_constructed() {
    use refield_test_facade_consumer::facade::structs::{Alias, Target};

    let expected = Target { value: 1, other: 2 };
    assert_eq!(refield!(Target { value: 1 }), expected);
    assert_eq!(Target! { value: 1 }, expected);
    assert_eq!(refield!(Alias { value: 1 }), expected);
    assert_eq!(Alias! { value: 1 }, expected);
}

#[test]
fn structs_can_be_constructed_in_a_crate_without_a_path() {
    use refield_test_facade_consumer::{facade::structs, foreign};

    for target in foreign::direct() {
        assert_eq!(target, models::PreparedModel { value: 1, other: 2 });
    }
    for target in foreign::facade() {
        assert_eq!(target, structs::Target { value: 1, other: 2 });
    }
}

#[test]
fn a_crate_that_only_depends_on_a_facade_can_define_structs() {
    let target =
        refield_test_facade_consumer::build(refield_test_facade_consumer::Raw { value: 3 });
    assert_eq!(target, refield_test_facade_consumer::Target { value: 3 });

    assert_eq!(
        refield_test_facade_consumer::build_default(),
        refield_test_facade_consumer::DefaultTarget { value: 4 }
    );
}

#[test]
fn annotated_items_can_be_nested_in_a_crate_without_a_path() {
    use refield_test_facade_consumer::nested::{Outer, Raw};

    let raw = Raw {
        first: 1,
        second: 2,
    };
    let expected = Outer {
        first: 12,
        second: 2,
    };
    assert_eq!(Outer::new(raw), expected);
}

// ---------------------------------------------------------------------------
// 33. `cfg` on explicit fields selects the automatic field instead
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct CfgFieldTarget {
    value: u8,
    other: u8,
}

#[allow(dead_code)]
struct CfgFieldRaw {
    value: u8,
    other: u8,
}

#[test]
fn cfg_disabled_explicit_fields_let_the_automatic_field_apply() {
    // The explicit `value` is stripped, so the automatic extraction fills it
    // from `raw`; `other` keeps its explicit value.
    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 7, other: 0 }..,
        #[cfg(any())]
        value: 200,
        other: 5,
    });
    assert_eq!(target, CfgFieldTarget { value: 7, other: 5 });

    // The enabled branch wins and suppresses the automatic field.
    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 7, other: 1 }..,
        #[cfg(all())]
        value: 9,
    });
    assert_eq!(target, CfgFieldTarget { value: 9, other: 1 });
}

#[test]
fn mutually_exclusive_explicit_candidates_keep_one_initializer() {
    // Both candidates are `cfg`-gated on the same predicate; exactly one
    // survives stripping and the automatic field must not appear at all.
    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 7, other: 2 }..,
        #[cfg(all())]
        value: 10,
        #[cfg(any())]
        value: 20,
    });
    assert_eq!(
        target,
        CfgFieldTarget {
            value: 10,
            other: 2
        }
    );
}

#[test]
fn cfg_attr_cfg_on_an_explicit_field_is_honored() {
    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 5, other: 3 }..,
        #[cfg_attr(all(), cfg(any()))]
        value: 100,
    });
    assert_eq!(target, CfgFieldTarget { value: 5, other: 3 });

    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 5, other: 3 }..,
        #[cfg_attr(any(), cfg(any()))]
        value: 100,
    });
    assert_eq!(
        target,
        CfgFieldTarget {
            value: 100,
            other: 3
        }
    );
}

#[test]
fn cfg_explicit_field_with_a_value_source_stays_single_evaluation() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let make_raw = || {
        log.borrow_mut().push("rest");
        CfgFieldRaw { value: 7, other: 1 }
    };
    let target = refield!(CfgFieldTarget {
        make_raw()..,
        #[cfg(any())]
        value: {
            log.borrow_mut().push("explicit value");
            100
        },
        other: {
            log.borrow_mut().push("explicit other");
            5
        },
    });
    assert_eq!(target, CfgFieldTarget { value: 7, other: 5 });
    assert_eq!(*log.borrow(), vec!["rest", "explicit other"]);

    // With both explicit entries active the value source is still evaluated
    // exactly once, before the explicit fields.
    log.borrow_mut().clear();
    let target = refield!(CfgFieldTarget {
        make_raw()..,
        #[cfg(all())]
        value: {
            log.borrow_mut().push("explicit value");
            100
        },
        other: {
            log.borrow_mut().push("explicit other");
            5
        },
    });
    assert_eq!(
        target,
        CfgFieldTarget {
            value: 100,
            other: 5
        }
    );
    assert_eq!(
        *log.borrow(),
        vec!["rest", "explicit value", "explicit other"]
    );
}

// ---------------------------------------------------------------------------
// 34. Explicit field attributes are processed by the compiler first
//
// A written field carrying any attribute routes the construction through a
// carrier struct, so `rustc` itself strips disabled fields and expands
// `cfg_attr` before the macro decides which automatic fields to emit.
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct PreparedTarget {
    value: u8,
    other: u8,
    converted: u8,
}

#[allow(dead_code)]
struct PreparedRaw {
    value: u8,
    other: u8,
    converted: u8,
}

fn prepared_raw() -> PreparedRaw {
    PreparedRaw {
        value: 7,
        other: 0,
        converted: 3,
    }
}

#[test]
fn disabled_explicit_fields_never_leak_their_expressions() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        // The disabled field names both an undefined macro and an unresolved
        // name; neither may reach the final expansion.
        #[cfg(any())]
        value: undefined_macro!(missing_name),
        #[cfg(any())]
        converted: missing_name + 1,
        other: 5,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 7,
            other: 5,
            converted: 3,
        }
    );
}

#[test]
fn attributes_inside_the_value_of_an_attributed_entry_are_its_own() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg(all())]
        value: {
            #[cfg(any())]
            let value = 1;
            #[cfg(all())]
            let value = 2;
            value
        },
    });
    assert_eq!(target.value, 2);
}

#[test]
fn attributed_constructions_of_one_struct_can_be_nested() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg(all())]
        other: refield!(PreparedTarget {
            prepared_raw()..,
            #[cfg(any())]
            other: 10,
            #[cfg(all())]
            other: refield!(PreparedTarget {
                prepared_raw()..,
                #[cfg(all())]
                other: 20,
            })
            .other,
        })
        .other,
    });
    assert_eq!((target.value, target.other), (7, 20));
}

#[test]
fn nested_cfg_attr_and_multiple_cfg_predicates_follow_rustc() {
    // A nested `cfg_attr` is expanded recursively by the compiler.
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg_attr(all(), cfg_attr(all(), cfg(any())))]
        value: 100,
        #[cfg_attr(all(), cfg(any()))]
        converted: 200,
        #[cfg(all())]
        #[cfg(any())]
        other: 300,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 7,
            other: 0,
            converted: 3
        }
    );

    // A true `cfg_attr` that expands to a true `cfg` keeps the field.
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg_attr(all(), cfg(all()))]
        value: 100,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 100,
            other: 0,
            converted: 3,
        }
    );
}

#[test]
fn mutually_exclusive_cfg_attr_candidates_keep_one_initializer() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg_attr(all(), cfg(all()))]
        value: 10,
        #[cfg_attr(all(), cfg(any()))]
        value: 20,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 10,
            other: 0,
            converted: 3,
        }
    );
}

#[test]
#[deny(unused_variables)]
fn non_cfg_attributes_reach_the_kept_initializer() {
    // `cfg_attr` expands to a lint attribute, which must still apply to the
    // kept field's expression after the carrier is discarded.
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg_attr(all(), allow(unused_variables))]
        value: {
            let unused = 1;
            42
        },
        other: 1,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 42,
            other: 1,
            converted: 3,
        }
    );
}

// The same attribute handling applies when the construction does not come
// through `refield!`: direct companion calls, annotated aliases, and the
// `Self`/associated-type spellings of an `#[refieldable] impl`.

#[refieldable]
type PreparedAlias = PreparedTarget;

trait PreparedBuilder {
    type Config;
    fn build(raw: PreparedRaw) -> Self::Config;
}

struct PreparedService;

#[refieldable]
impl PreparedBuilder for PreparedService {
    type Config = PreparedTarget;

    fn build(raw: PreparedRaw) -> Self::Config {
        refield!(Self::Config {
            #[cfg(any())]
            value: 100,
            other: 8,
            ..raw
        })
    }
}

#[test]
fn every_construction_entry_processes_attributes_the_same_way() {
    let direct = PreparedTarget! {
        prepared_raw()..,
        #[cfg(any())]
        value: 100,
        other: 2,
    };
    assert_eq!(
        direct,
        PreparedTarget {
            value: 7,
            other: 2,
            converted: 3
        }
    );

    let alias = PreparedAlias! {
        prepared_raw()..,
        #[cfg(any())]
        value: 100,
    };
    assert_eq!(
        alias,
        PreparedTarget {
            value: 7,
            other: 0,
            converted: 3
        }
    );

    let via_refield = refield!(PreparedAlias as PreparedTarget {
        prepared_raw()..,
        #[cfg(any())]
        value: 100,
    });
    assert_eq!(
        via_refield,
        PreparedTarget {
            value: 7,
            other: 0,
            converted: 3
        }
    );

    let via_self = PreparedService::build(prepared_raw());
    assert_eq!(
        via_self,
        PreparedTarget {
            value: 7,
            other: 8,
            converted: 3
        }
    );

    let via_assoc = refield!(<PreparedService as PreparedBuilder>::Config as PreparedTarget {
        prepared_raw()..,
        #[cfg(any())]
        value: 100,
        other: 9,
    });
    assert_eq!(
        via_assoc,
        PreparedTarget {
            value: 7,
            other: 9,
            converted: 3
        }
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

mod prepared_flow {
    use super::{PreparedRaw, PreparedTarget};
    use refield::refield;

    // The control flow below runs inside the field expression, so the helper
    // reuses the caller's local variables, `?`, `return`, and labels.
    pub fn try_build(raw: PreparedRaw, fail: bool) -> Result<PreparedTarget, &'static str> {
        let base: u8 = if fail { Err("failed")? } else { 10 };
        Ok(refield!(PreparedTarget {
            #[cfg(all())]
            value: {
                let parsed: u8 = "5".parse().map_err(|_| "parse")?;
                parsed + base
            },
            ..raw
        }))
    }

    pub fn early_return(raw: PreparedRaw, early: bool) -> PreparedTarget {
        refield!(PreparedTarget {
            #[cfg(all())]
            value: if early {
                return PreparedTarget {
                    value: 99,
                    other: 0,
                    converted: 0,
                };
            } else {
                1
            },
            ..raw
        })
    }

    #[allow(unreachable_code)]
    pub fn break_with_label(raw: PreparedRaw) -> PreparedTarget {
        // A labeled block: the written field expression breaks out of it and
        // the `..source` is never reached.
        'outer: {
            refield!(PreparedTarget {
                #[cfg(all())]
                value: break 'outer PreparedTarget {
                    value: raw.value + 50,
                    other: raw.other,
                    converted: raw.converted,
                },
                ..raw
            })
        }
    }

    // `const` helpers and the carrier both work in a `const fn`.
    pub const fn build_const(raw: PreparedRaw) -> PreparedTarget {
        refield!(PreparedTarget {
            #[cfg(all())]
            value: raw.value + 10,
            ..raw
        })
    }

    pub async fn bump(value: u8) -> u8 {
        value + 1
    }

    pub async fn build_async(raw: PreparedRaw) -> PreparedTarget {
        refield!(PreparedTarget {
            #[cfg(all())]
            value: bump(raw.value).await,
            ..raw
        })
    }

    pub fn block_on<F: core::future::Future>(future: F) -> F::Output {
        use core::task::{Context, Poll, Waker};

        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        let mut future = core::pin::pin!(future);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("the test future is always ready"),
        }
    }
}

#[test]
fn attributes_leave_question_mark_return_break_and_const_working() {
    let raw = prepared_raw();
    assert_eq!(
        prepared_flow::try_build(raw, false).unwrap(),
        PreparedTarget {
            value: 15,
            other: 0,
            converted: 3
        }
    );
    assert!(prepared_flow::try_build(prepared_raw(), true).is_err());
    assert_eq!(
        prepared_flow::early_return(prepared_raw(), true),
        PreparedTarget {
            value: 99,
            other: 0,
            converted: 0
        }
    );
    assert_eq!(
        prepared_flow::break_with_label(prepared_raw()),
        PreparedTarget {
            value: 57,
            other: 0,
            converted: 3
        }
    );
    const CONST_BUILT: PreparedTarget = prepared_flow::build_const(PreparedRaw {
        value: 1,
        other: 2,
        converted: 3,
    });
    assert_eq!(
        CONST_BUILT,
        PreparedTarget {
            value: 11,
            other: 2,
            converted: 3
        }
    );
}

#[test]
fn attributes_work_across_await_points() {
    let target = prepared_flow::block_on(prepared_flow::build_async(prepared_raw()));
    assert_eq!(
        target,
        PreparedTarget {
            value: 8,
            other: 0,
            converted: 3,
        }
    );
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct PreparedInner {
    value: u8,
}

#[test]
fn a_kept_expression_may_contain_other_macros() {
    // The kept expression is not expanded by `refield!` itself; nested macros
    // expand at the original position, where `inner` is in scope.
    let inner = PreparedInner { value: 4 };
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg(all())]
        value: refield!(PreparedInner { ..inner }).value + stringify!(nested).len() as u8,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 10,
            other: 0,
            converted: 3,
        }
    );
}

#[test]
fn a_kept_expression_may_define_and_call_dollar_macros() {
    // A `macro_rules!` written inside a kept expression uses `$` tokens that
    // belong to the user's macro, not to the prepared callback that rebuilds
    // the construction. Both an attributed field expression and a value
    // source block are covered here, so the escaping applies to the whole
    // final expression.
    let target = refield!(PreparedTarget {
        {
            macro_rules! count {
                ($($value:expr),*) => {{
                    let mut total = 0;
                    $(total += $value;)*
                    total
                }};
            }
            PreparedRaw {
                value: 0,
                other: count!(4, 5),
                converted: 3,
            }
        }..,
        #[cfg(all())]
        value: {
            macro_rules! sum {
                ($($value:expr),*) => { 0 $(+ $value)* };
            }
            sum!(1, 2, 3)
        },
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 6,
            other: 9,
            converted: 3,
        }
    );
}

#[test]
fn a_disabled_field_does_not_expand_its_compile_error() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg(any())]
        value: compile_error!("the disabled field must be stripped before expansion"),
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 7,
            other: 0,
            converted: 3
        }
    );
}

#[test]
fn prepared_carriers_work_in_a_no_std_crate() {
    let model = models::build_prepared(models::PreparedRaw { value: 4, other: 9 });
    assert_eq!(model, models::PreparedModel { value: 4, other: 9 });
}

#[test]
fn facade_only_dependency_prepares_attributed_fields() {
    let target =
        refield_test_facade_consumer::build_with_attribute(refield_test_facade_consumer::Raw {
            value: 6,
        });
    assert_eq!(target, refield_test_facade_consumer::Target { value: 6 });
}

// ---------------------------------------------------------------------------
// 35. Explicit fields keep their native literal position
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
// 36. `#[forbid(deprecated)]` survives a clean schema
// ---------------------------------------------------------------------------

mod forbid_without_deprecations {
    use super::*;

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Clean {
        a: i32,
        b: i32,
    }

    #[allow(dead_code)]
    struct Raw {
        a: i32,
        b: i32,
    }

    // The macro only emits `#[allow(deprecated)]` for automatic fields whose
    // target field really is deprecated. A schema without any deprecation must
    // therefore compile even where the lint is forbidden.
    #[test]
    #[forbid(deprecated)]
    fn clean_schema_has_no_injected_allow() {
        let target = refield!(Clean {
            Raw { a: 0, b: 2 }..,
            a: 1,
        });
        assert_eq!(target, Clean { a: 1, b: 2 });
    }
}

// ---------------------------------------------------------------------------
// 37. Field-less targets still evaluate their value source once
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
// 38. Conventional Rust targets keep their literal shape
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
// 39. The written source position decides when the source is read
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
        let target = prepared_flow::block_on(assert_send(build_async()));
        assert_eq!(target, ConstPair { a: 1, b: 30 });
    }
}

// ---------------------------------------------------------------------------
// 40. `Drop` targets and sources, const generics, bounds, and projections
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

// ---------------------------------------------------------------------------
// 41. Borrowed value sources and attributed written fields keep their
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

// ---------------------------------------------------------------------------
// 42. Cleanup when a written field or the source fails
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

// ---------------------------------------------------------------------------
// 43. Inference without an outer annotation and `Option` coercion
// ---------------------------------------------------------------------------

mod unannotated_inference {
    use super::*;

    struct Raw {
        n: u8,
    }

    #[derive(Refield)]
    struct Callback<T> {
        value: T,
        f: fn(&T) -> usize,
        n: u8,
    }

    #[test]
    fn a_typed_field_decides_the_generic_before_a_closure() {
        // No annotation anywhere: `value: 42u32` fixes `T`, then the closure
        // parameter is inferred from `f`'s field type.
        let callback = refield!(Callback {
            Raw { n: 1 }..,
            value: 42u32,
            f: |value| *value as usize,
        });
        assert_eq!(((callback.f)(&callback.value), callback.n), (42, 1));
    }

    #[derive(Refield)]
    struct WithDefault<X = String> {
        val: X,
        n: u8,
    }

    fn type_name_of<T>(_: &T) -> &'static str {
        std::any::type_name::<T>()
    }

    #[test]
    fn a_written_field_overrides_a_default_generic_without_annotation() {
        let place = Raw { n: 2 };
        let target = refield!(WithDefault {
            val: 42u32,
            ..place
        });
        assert!(type_name_of(&target.val).ends_with("u32"));
        assert_eq!((target.val, target.n), (42, 2));
    }

    #[derive(Refield)]
    struct Named<'a> {
        #[refield(default = "anonymous")]
        name: &'a str,
    }

    struct NamedRaw<'a> {
        name: &'a String,
    }

    #[test]
    fn a_source_field_coerces_to_the_field_type() {
        // `&String` becomes `&str` at the field, like a native literal.
        let owned = String::from("owned");
        let named = refield!(Named {
            ..NamedRaw { name: &owned }
        });
        assert_eq!(named.name, "owned");
        let named = refield!(Named {});
        assert_eq!(named.name, "anonymous");
    }
}

// ---------------------------------------------------------------------------
// 44. Evaluation, names, references, and defaults in detail
// ---------------------------------------------------------------------------

/// Naming the source runs nothing, so it is read in place, like the fields that
/// would be written by hand. Every operation in it runs once.
mod names_and_operations {
    use super::{EventLog, Events, record};
    use refield::{Refield, refield};
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::ops::{Deref, Index};
    use std::rc::Rc;

    // Not `Copy`, so nothing below can be reading a copy of a whole `Raw`.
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
        // Neither static has to be borrowed.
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
        // A constant can be moved out of.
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
        // A field that was moved before does not matter if it is not read.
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

    /// Counts how often it is looked up or dereferenced.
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
                // It runs even if nothing is read from it, before any field.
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
        // In a block, it is a value.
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
        // Copied before the written field changes it.
        let mut pairs = [Pair { a: 1, b: 2 }];
        let target = refield!(Target { pairs[0].., b: { pairs[0].a = 9; pairs[0].a } });
        assert_eq!(target, Target { a: 1, b: 9 });
        assert_eq!(refield!(Target { ..pairs[0] }), Target { a: 9, b: 2 });

        let by_name = HashMap::from([(String::from("key"), raw(7, 8))]);
        let target = refield!(Target { &by_name["key"].., a: 0 });
        assert_eq!(target, Target { a: 0, b: 8 });
        // An element can also be a pointer to the source.
        let boxed = [Box::new(raw(1, 2))];
        let borrowed = [&*boxed[0]];
        assert_eq!(refield!(Target { ..borrowed[0] }), Target { a: 1, b: 2 });
        assert_eq!(refield!(Target { ..&boxed[0] }), Target { a: 1, b: 2 });
    }

    /// The elements may be at an odd address, so no reference can point to one.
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
        // SAFETY: nothing else in the program names these statics.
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

/// Expressions that arrive from a `macro_rules!` in an invisible group.
mod expressions_from_fragments {
    use refield::{Refield, refield};

    struct Raw {
        name: String,
        count: u8,
        rest: String,
    }

    fn raw() -> Raw {
        Raw {
            name: "name".into(),
            count: 1,
            rest: "rest".into(),
        }
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Target {
        name: String,
        count: u8,
    }

    macro_rules! counted {
        ($raw:expr) => {
            Target! { count: 2, ..$raw }
        };
    }

    #[test]
    fn a_place_is_read_in_place() {
        struct Holder {
            raw: Raw,
        }
        let expected = |count| Target {
            name: "name".into(),
            count,
        };
        let holder = Holder { raw: raw() };
        assert_eq!(counted!(holder.raw), expected(2));
        assert_eq!((holder.raw.count, &*holder.raw.rest), (1, "rest"));
        let boxed = Box::new(raw());
        assert_eq!(counted!(boxed), expected(2));
        assert_eq!(boxed.rest, "rest");
    }

    macro_rules! defaulted {
        ($default:expr) => {
            #[derive(Refield)]
            struct Defaulted {
                #[refield(default = $default)]
                count: u8,
            }
        };
    }

    defaulted!(3 + 4);

    #[test]
    fn a_default_can_be_a_fragment() {
        assert_eq!(refield!(Defaulted { ..raw() }).count, 1);
        assert_eq!(refield!(Defaulted {}).count, 7);
    }
}

/// Expressions in attributes that look like something simpler.
mod attribute_expressions {
    use refield::{Refield, refield};

    #[derive(Refield)]
    struct Target {
        // Not the statements of the helper: `break` needs the label.
        #[refield(default = 'found: {
            if cfg!(all()) {
                break 'found 7;
            }
            1
        })]
        b: u8,
    }

    #[test]
    fn a_default_can_be_a_labelled_block() {
        assert_eq!(refield!(Target {}).b, 7);
    }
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

/// `ref` reads `&source.field` instead of moving the field.
mod by_reference {
    use refield::{Refield, refield};

    struct Tls {
        cert: String,
        key: String,
    }

    struct Raw {
        host: String,
        tags: Vec<String>,
        port: u16,
        tls: Tls,
    }

    fn raw() -> Raw {
        Raw {
            host: "host".into(),
            tags: vec!["a".into(), "b".into()],
            port: 80,
            tls: Tls {
                cert: "cert".into(),
                key: "secret".into(),
            },
        }
    }

    /// Borrows what it can, and takes the rest.
    #[derive(Refield)]
    #[refield(ref)]
    struct Partly<'a> {
        host: &'a str,
        #[refield(ref = false)]
        tags: &'a mut Vec<String>,
        #[refield(ref = false)]
        port: u16,
    }

    #[test]
    fn a_field_takes_back_what_is_said_for_all() {
        struct Raw<'a> {
            host: String,
            tags: &'a mut Vec<String>,
            port: u16,
        }

        let mut tags = Vec::new();
        let raw = Raw {
            host: "host".into(),
            tags: &mut tags,
            port: 80,
        };
        let partly = refield!(Partly { ..raw });
        partly.tags.push(partly.host.into());
        assert_eq!(partly.port, 80);
        assert_eq!(raw.host, "host");
        assert_eq!(tags, ["host"]);
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct View<'a> {
        #[refield(ref)]
        host: &'a str,
        #[refield(ref)]
        tags: &'a [String],
        port: u16,
        key: &'a str,
    }

    #[test]
    fn a_view_borrows_from_the_source() {
        fn view(raw: &Raw) -> View<'_> {
            refield!(View {
                key: &raw.tls.key,
                ..raw
            })
        }

        let raw = raw();
        let borrowed = view(&raw);
        assert!(std::ptr::eq(borrowed.host, raw.host.as_str()));
        assert!(std::ptr::eq(borrowed.tags, raw.tags.as_slice()));
        assert_eq!((borrowed.port, borrowed.key), (80, "secret"));

        // Other fields may be moved while the view borrows from the rest.
        let cert = raw.tls.cert;
        let borrowed = refield!(View { key: "", ..raw });
        assert_eq!((borrowed.host, &*cert), ("host", "cert"));
    }

    // `Drop` forbids moving fields out, but not borrowing them.
    struct Guarded {
        name: String,
    }

    impl Drop for Guarded {
        fn drop(&mut self) {
            self.name.clear();
        }
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Named<'a> {
        #[refield(ref)]
        name: &'a str,
    }

    #[test]
    fn a_source_with_a_destructor_can_be_borrowed() {
        let guarded = Guarded {
            name: "guarded".into(),
        };
        assert_eq!(refield!(Named { ..guarded }).name, "guarded");
    }

    struct Frame {
        head: u8,
        body: [u8; 3],
    }

    #[derive(Refield)]
    struct FrameView<'a> {
        head: u8,
        #[refield(ref)]
        body: &'a [u8],
    }

    const fn frame_view(frame: &Frame) -> FrameView<'_> {
        refield!(FrameView { ..frame })
    }

    static FRAME: Frame = Frame {
        head: 1,
        body: [2, 3, 4],
    };
    static FRAME_VIEW: FrameView<'static> = frame_view(&FRAME);

    #[test]
    fn views_can_be_built_in_const_contexts() {
        assert_eq!((FRAME_VIEW.head, FRAME_VIEW.body), (1, &[2, 3, 4][..]));
    }
}

/// `field: _` takes the declared default instead of reading the source.
mod written_placeholders {
    use refield::{Refield, refield};
    use std::cell::RefCell;

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Config {
        host: String,
        #[refield(default = 60)]
        ttl: u32,
        #[refield(default)]
        retries: u8,
    }

    // Has no `ttl`, which `..raw` would ask for.
    struct Raw {
        host: String,
        retries: u8,
    }

    fn raw() -> Raw {
        Raw {
            host: "host".into(),
            retries: 3,
        }
    }

    fn config(ttl: u32, retries: u8) -> Config {
        Config {
            host: "host".into(),
            ttl,
            retries,
        }
    }

    #[test]
    fn a_placeholder_takes_the_declared_default() {
        let place = raw();
        assert_eq!(refield!(Config { ttl: _, ..place }), config(60, 3));
        assert_eq!(
            refield!(Config { raw().., ttl: _, retries: _ }),
            config(60, 0)
        );
        assert_eq!(Config! { ttl: _, host: "host".into() }, config(60, 0));
    }

    #[test]
    fn a_disabled_placeholder_reads_the_source() {
        let full = || config(7, 3);
        let kept = refield!(Config { full().., #[cfg(all())] ttl: _ });
        assert_eq!(kept, config(60, 3));
        let disabled = refield!(Config { full().., #[cfg(any())] ttl: _ });
        assert_eq!(disabled, config(7, 3));
    }

    thread_local! {
        static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    fn note(event: &'static str) -> u8 {
        LOG.with_borrow_mut(|log| log.push(event));
        0
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Ordered {
        a: u8,
        #[refield(default = note("default"))]
        b: u8,
        c: u8,
    }

    #[test]
    fn a_placeholder_is_evaluated_where_it_is_written() {
        refield!(Ordered {
            c: note("c"),
            b: _,
            a: note("a")
        });
        assert_eq!(LOG.with_borrow_mut(std::mem::take), ["c", "default", "a"]);
    }

    const fn const_config(raw: ConstConfig) -> ConstConfig {
        refield!(ConstConfig { ttl: _, ..raw })
    }

    #[derive(Refield)]
    struct ConstConfig {
        port: u16,
        #[refield(default = const { 60 })]
        ttl: u32,
    }

    #[test]
    fn a_placeholder_works_in_const_fn() {
        const CONFIG: ConstConfig = const_config(ConstConfig { port: 1, ttl: 2 });
        assert_eq!((CONFIG.port, CONFIG.ttl), (1, 60));
    }
}

// ---------------------------------------------------------------------------
// 45. A `macro_rules!` passes the body or the type on as a fragment
// ---------------------------------------------------------------------------

mod body_fragments {
    use super::*;

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Target {
        value: u8,
    }

    struct Raw {
        value: u8,
    }

    #[refieldable]
    impl Target {
        fn build(raw: Raw) -> Self {
            as_block!(Self { ..raw })
        }
    }

    // `block` and `expr` fragments arrive inside an invisible group.
    macro_rules! as_block {
        ($target:ident $body:block) => {
            refield!($target $body)
        };
    }
    use as_block;

    macro_rules! as_expr {
        ($target:ident $body:expr) => {
            refield!($target $body)
        };
    }

    macro_rules! as_token {
        ($target:ident $body:tt) => {
            refield!($target $body)
        };
    }

    #[test]
    fn the_body_can_be_any_fragment() {
        let raw = Raw { value: 1 };
        assert_eq!(as_block!(Target { raw.. }), Target { value: 1 });
        assert_eq!(as_expr!(Target { ..raw }), Target { value: 1 });
        assert_eq!(as_token!(Target { value: 2, ..raw }), Target { value: 2 });
        assert_eq!(Target::build(raw), Target { value: 1 });
    }
}

mod type_fragments {
    use super::*;

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Target<T> {
        value: T,
    }

    struct Raw {
        value: u8,
    }

    trait Build {
        type Output;

        fn build(self) -> Self::Output;
    }

    macro_rules! annotate {
        ($ty:ty) => {
            #[refieldable]
            type Alias = $ty;

            #[refieldable]
            impl $ty {
                fn new(raw: Raw) -> Self {
                    refield!(Self { ..raw })
                }
            }

            #[refieldable]
            impl Build for Raw {
                type Output = $ty;

                fn build(self) -> Self::Output {
                    refield!(Self::Output { ..self })
                }
            }

            fn construct(raw: Raw) -> $ty {
                refield!($ty { ..raw })
            }
        };
    }
    annotate!(Target<u8>);

    #[test]
    fn a_type_can_be_a_fragment_wherever_it_is_named() {
        let target = Target { value: 1 };
        let raw = || Raw { value: 1 };
        assert_eq!(refield!(Alias { ..raw() }), target);
        assert_eq!(Target::new(raw()), target);
        assert_eq!(raw().build(), target);
        assert_eq!(construct(raw()), target);
    }
}

// The expression is the body of a method, where a leading block is a statement
// unless it is put in parentheses.
mod expressions_that_start_with_a_block {
    use super::*;

    #[derive(Refield, Debug, PartialEq)]
    struct Target {
        #[refield(default = match 0 { 0 => 1, _ => 2 } + 1)]
        matched: u8,
        #[refield(default = if cfg!(all()) { 1 } else { 2 } + 1)]
        chosen: u8,
    }

    #[test]
    fn they_are_read_to_their_end() {
        let (matched, chosen) = (2, 2);
        assert_eq!(refield!(Target {}), Target { matched, chosen });
    }
}

// A fragment is one operand, whatever it consists of, as in a native literal.
mod fragments_in_expressions {
    use super::*;

    #[derive(Refield)]
    struct Target {
        a: i32,
        b: i32,
    }

    struct Raw {
        b: i32,
    }

    macro_rules! assert_native {
        ($sum:expr) => {{
            let raw = Raw { b: 0 };
            let twice = $sum * 2;
            assert_eq!(refield!(Target { a: $sum * 2, ..raw }).a, twice);
            assert_eq!(Target! { a: $sum * 2, ..raw }.a, twice);
            assert_eq!(refield!(Target { a: -$sum, ..raw }).a, -$sum);
            assert_eq!(refield!(Target { a: $sum.pow(2), ..raw }).a, $sum.pow(2));
            assert_eq!(refield!(Target { a: { let sum = $sum * 2; sum }, ..raw }).a, twice);
            assert_eq!(refield!(Target { a: i32::max($sum * 2, 0), ..raw }).a, twice);
            assert_eq!(refield!(Target { #[cfg(all())] a: $sum * 2, ..raw }).a, twice);
            assert_eq!(refield!(Target { for<X> X: $sum * 2 }).b, twice);
            assert_eq!(refield!(Target { Raw { b: $sum * 2 }.., a: 0 }).b, twice);
            let nested = refield!(Target { a: refield!(Target { a: $sum * 2, ..raw }).a, ..raw });
            assert_eq!(nested.a, twice);
        }};
    }

    #[test]
    fn a_fragment_is_one_operand_of_a_value() {
        assert_native!(1i32 + 1);
    }

    macro_rules! defaulted {
        ($sum:expr) => {
            #[derive(Refield)]
            struct Defaulted {
                #[refield(default = $sum * 2)]
                value: i32,
                #[refield(default(where i32: Copy { $sum * 2 }))]
                bounded: i32,
            }
        };
    }
    defaulted!(1 + 1);

    #[test]
    fn a_fragment_is_one_operand_of_a_default() {
        let defaulted = refield!(Defaulted {});
        assert_eq!((defaulted.value, defaulted.bounded), (4, 4));
    }
}

// ---------------------------------------------------------------------------
// 46. One `macro_rules!` generates structs in two crates
// ---------------------------------------------------------------------------

mod generated_in_two_crates {
    use super::*;
    use refield_test_facade_consumer::generated;

    mod local {
        refield_test_facade_consumer::facade::generate!(u8);
    }

    // The schemas of these pairs do not fit each other, which the compile-fail
    // doctests check. Each fits its own struct.
    #[test]
    fn every_struct_is_constructed_with_its_own_schema() {
        struct Raw {
            value: u8,
        }

        let raw = Raw { value: 1 };
        let target = refield!(local::WithArgument { ..raw });
        assert_eq!(target, local::WithArgument { value: 1 });
        let target = refield!(local::WithoutArgument { ..raw });
        assert_eq!(target, local::WithoutArgument { value: 1 });
        let target = refield!(generated::WithArgument { ..raw });
        assert_eq!(target, generated::WithArgument { value: 1 });
        let target = refield!(generated::WithoutArgument { ..raw });
        assert_eq!(target, generated::WithoutArgument { value: 1 });
    }
}

// ---------------------------------------------------------------------------
// 47. `for<X>` writes every field that fits
// ---------------------------------------------------------------------------

mod fields_written_at_once {
    use super::*;

    struct Raw {
        old_host: &'static str,
        old_max_size: u8,
        ttl: u8,
        spare: NonClone,
    }

    fn raw() -> Raw {
        Raw {
            old_host: "host",
            old_max_size: 2,
            ttl: 3,
            spare: NonClone("spare".into()),
        }
    }

    #[refieldable]
    #[derive(Debug, PartialEq, Eq)]
    struct Target {
        new_host: String,
        new_max_size: u32,
        ttl: u8,
        #[refield(default = 7)]
        cache_hits: u8,
        #[refield(default)]
        cache_misses: u8,
    }

    fn target(new_host: &str, new_max_size: u32) -> Target {
        Target {
            new_host: new_host.into(),
            new_max_size,
            ttl: 3,
            cache_hits: 7,
            cache_misses: 0,
        }
    }

    #[test]
    fn each_field_gets_its_own_name_and_type() {
        let raw = raw();
        let built = refield!(Target {
            for<X> new_X: raw.old_X.into(),
            for<X> cache_X: _,
            ..raw
        });
        assert_eq!(built, target("host", 2));
        assert_eq!(raw.spare, NonClone("spare".into()));
    }

    #[test]
    fn an_own_entry_takes_precedence_wherever_it_is() {
        let raw = raw();
        let built = Target! {
            raw..,
            for<X> new_X: raw.old_X.into(),
            new_max_size: 9,
            for<X> cache_X: _,
        };
        assert_eq!(built, target("host", 9));
    }

    #[test]
    fn attributes_apply_to_every_field() {
        let raw = raw();
        let built = refield!(Target {
            #[cfg(any())]
            new_host: "never".into(),
            #[cfg(any())]
            for<X> nothing_X: missing.X,
            #[cfg(all())]
            for<X> new_X: raw.old_X.into(),
            for<X> cache_X: _,
            ..raw
        });
        assert_eq!(built, target("host", 2));
    }

    macro_rules! renamed {
        ($target:ident, $raw:expr, $prefix:ident) => {{
            let raw = $raw;
            refield!($target { raw.., for<X> new_X: raw.old_X.into(), for<X> cache_X: _ })
        }};
    }

    #[refieldable]
    impl Target {
        fn build(raw: &Raw) -> Self {
            refield!(Self { for<X> new_X: raw.old_X.into(), for<X> cache_X: _, ..raw })
        }
    }

    #[test]
    fn it_works_in_macros_and_for_self() {
        assert_eq!(renamed!(Target, raw(), old), target("host", 2));
        assert_eq!(Target::build(&raw()), target("host", 2));
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Parsed {
        a: u8,
        b: i64,
    }

    #[test]
    fn the_value_is_any_expression_evaluated_for_each_field() {
        struct Text {
            a: &'static str,
            b: &'static str,
        }

        fn parse(raw: &Text, calls: &Cell<u8>) -> Result<Parsed, String> {
            Ok(refield!(Parsed {
                for<NAME> NAME: {
                    calls.set(calls.get() + 1);
                    let NAME = raw.NAME.trim();
                    NAME.parse().map_err(|_| format!("{} = {:?}", stringify!(NAME), raw.NAME))?
                },
            }))
        }

        let calls = Cell::new(0);
        let raw = Text { a: "1 ", b: "-2" };
        assert_eq!(parse(&raw, &calls), Ok(Parsed { a: 1, b: -2 }));
        assert_eq!(calls.take(), 2);
        let raw = Text { a: "1", b: "x" };
        assert_eq!(parse(&raw, &calls), Err("b = \"x\"".into()));
    }

    #[test]
    fn an_entry_is_evaluated_where_it_is_written_in_declaration_order() {
        #[derive(Refield)]
        struct Declared {
            c: &'static str,
            a: &'static str,
            b: &'static str,
        }

        let log = RefCell::new(Vec::new());
        let note = |event| {
            log.borrow_mut().push(event);
            event
        };
        let first = refield!(Declared { for<X> X: note(stringify!(X)), a: note("own") });
        assert_eq!(log.take(), ["c", "b", "own"]);
        let last = refield!(Declared { a: note("own"), for<X> X: note(stringify!(X)) });
        assert_eq!(log.take(), ["own", "c", "b"]);
        assert_eq!((first.c, first.a, first.b), (last.c, last.a, last.b));
    }

    #[test]
    fn an_entry_can_move_what_the_ones_before_it_borrow() {
        #[derive(Refield)]
        struct Counted {
            len: usize,
            new_a: String,
        }

        struct Raw {
            old_a: String,
        }

        let raw = Raw {
            old_a: "abc".into(),
        };
        let counted = refield!(Counted { len: raw.old_a.len(), for<X> new_X: raw.old_X });
        assert_eq!((counted.len, &*counted.new_a), (3, "abc"));
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Pair(u16, u16);

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Pairs {
        r#in: Pair,
        out: Pair,
    }

    #[test]
    fn it_nests_and_names_tuple_fields_and_keywords() {
        struct Raw {
            r#in: (u8, u8),
            out: (u8, u8),
        }
        let raw = Raw {
            r#in: (1, 2),
            out: (3, 4),
        };
        let pairs = refield!(Pairs { for<X> X: refield!(Pair { for<I> I: raw.X.I.into() }) });
        assert_eq!(
            pairs,
            Pairs {
                r#in: Pair(1, 2),
                out: Pair(3, 4)
            }
        );
    }

    #[test]
    fn a_number_in_a_name_is_taken_as_it_is_written() {
        #[derive(Refield)]
        struct Days {
            day_01: String,
            day_1: String,
        }

        let days = refield!(Days { for<X> day_X: stringify!(X).into() });
        assert_eq!((&*days.day_01, &*days.day_1), ("01", "1"));
    }

    #[test]
    fn a_shorthand_takes_the_locals_of_the_same_names() {
        let (a, b) = (1, 2);
        assert_eq!(refield!(Parsed { for<X> X }), Parsed { a: 1, b: 2 });
    }

    const fn swapped(pair: Pair) -> Parsed {
        refield!(Parsed { a: pair.1 as u8, for<X> X: pair.0 as _ })
    }

    #[test]
    fn it_works_in_const_contexts() {
        const SWAPPED: Parsed = swapped(Pair(1, 2));
        assert_eq!(SWAPPED, Parsed { a: 2, b: 1 });
    }
}
