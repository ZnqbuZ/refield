//! Defaults: what they can use, when they are evaluated, and `field: _`.

use super::*;

// ---------------------------------------------------------------------------
// Defaults and written fields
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

    // A written value is used instead of the default.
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

    // Without a source, the fields that are not written get their defaults.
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
// What a default can use: generic parameters, private functions, `const`, bounds
// ---------------------------------------------------------------------------

// The default is the value of a method in `impl<T: Default> GenericDefaultTarget<T>`, so it can
// use `T` and the bounds of the struct.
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

// A default can use private items of the module that defines the struct, even if the
// construction is in another module.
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

// The struct has no bound on `T`. The default has one, which only applies where the default is
// used.
#[derive(Refield, Debug, PartialEq, Eq)]
struct BoundedTarget<T> {
    #[refield(default(where T: Default || T::default()))]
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

// A default in a `const` block can be used in a constant.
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

// Only the default of `port` is `const`. The struct can still be constructed in a constant if
// `retries` is written.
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

// A default in a `const` block can use the generic parameters and the bounds of the default.
#[derive(Refield, Debug, PartialEq, Eq)]
struct AssociatedConstTarget<T> {
    #[refield(default(where T: Initial || const { T::INITIAL }))]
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

// The defaults are methods of the struct, so they also exist for an alias of the struct.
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
// Defaults of structs from other crates
// ---------------------------------------------------------------------------

// The default of `retries` calls the function `default_retries`, which is private in the other
// crate.
struct CrossCrateRaw<T> {
    host: String,
    retries: u8,
    payload: T,
}

#[test]
fn cross_crate_private_helpers_and_generic_defaults_resolve_at_definition_site() {
    // With the generic argument, and without a source.
    let model = refield!(models::CrossCrateModel::<Vec<u8>> {
        host: "cache.example".into(),
    });
    assert_eq!(model.host, "cache.example");
    assert_eq!(
        model.retries, 3,
        "private `default_retries` ran in its crate"
    );
    assert_eq!(model.payload, Vec::<u8>::new());

    // Without the generic argument. The compiler knows it from the type of `model`, also for
    // the methods that return the defaults.
    let raw = CrossCrateRaw {
        host: "noturbofish.example".into(),
        retries: 9,
        payload: vec![1_u8, 2],
    };
    let model: models::CrossCrateModel<Vec<u8>> = refield!(models::CrossCrateModel { ..raw });
    assert_eq!(model.host, "noturbofish.example");
    assert_eq!(model.retries, 9);
    assert_eq!(model.payload, vec![1, 2]);

    // The same with the companion macro.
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

    // An alias of a tuple struct in another crate.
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

    // An alias of a tuple struct in this crate.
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
// A default is only evaluated if it is used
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
    // With a source, the field is read from it.
    LAZY_LOG.take();
    let target = refield!(LazyTarget {
        ..LazyRaw { value: 5 }
    });
    assert_eq!(target, LazyTarget { value: 5 });
    assert!(LAZY_LOG.take().is_empty());

    // Without a source, the default is evaluated.
    LAZY_LOG.take();
    let target = LazyTarget! {};
    assert_eq!(target, LazyTarget { value: 30 });
    assert_eq!(LAZY_LOG.take(), ["default called"]);

    // A written field is used instead of the default.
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
// A block as a default
// ---------------------------------------------------------------------------

// A block is the body of the generated method. If it were inside of another pair of braces,
// there would be a warning.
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

/// `field: _` stands for the default of the field, even if there is a source.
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

    // This source has no field `ttl`, so `ttl` has to be written.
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

/// Defaults that need special care, because they look like a simple block.
mod attribute_expressions {
    use refield::{Refield, refield};

    #[derive(Refield)]
    struct Target {
        // The generated method must contain the block together with its label, since `break`
        // needs it.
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
