//! Associated types, with the struct after `as` or in an `impl` block with `#[refieldable]`.

// `#[cfg(all())]` is deliberately used to mark an always-true candidate branch.
#![allow(clippy::non_minimal_cfg)]

use super::*;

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
// `#[cfg]`-gated associated type definitions inside `#[refieldable] impl`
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
// Renamed trait imports in `<Self as Trait>::Assoc`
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
