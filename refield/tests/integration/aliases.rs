//! Type aliases with `#[refieldable]`, in place of the struct.

use super::*;

// ---------------------------------------------------------------------------
// Type aliases with `#[refieldable]` in modules, renamed, and in chains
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

        // The alias is defined in a module and not in the root of the crate.
        #[refieldable]
        pub type NestedAlias = NestedConfig;
    }

    pub mod chain {
        use super::schema::NestedAlias;
        use refield::refieldable;

        // The alias of an alias. The name `NestedAlias` only has to be valid in this module,
        // and not where `ChainedAlias` is constructed.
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
    // `Renamed! { ... }` expands to a struct literal with the name `NestedAlias`, which is the
    // name in the definition. A `macro_rules!` finds this name where it is called, so
    // `NestedAlias` has to be imported as well. `refield!(Renamed { ... })` does not need this
    // import, because the struct literal has the name that the user writes.
    use alias_scope::schema::NestedAlias;
    use alias_scope::schema::NestedAlias as Renamed;

    let raw = || alias_scope::schema::NestedRaw {
        port: 8080,
        host: "nested".into(),
    };

    // The renamed alias with `refield!`.
    let config = refield!(Renamed { ..raw() });
    assert_eq!(
        config,
        alias_scope::schema::NestedConfig {
            port: 8080,
            host: "nested".into(),
        }
    );

    // The renamed companion macro.
    let config = Renamed! { raw().., port: 9090 };
    assert_eq!(config.port, 9090);
    assert_eq!(config.host, "nested");

    // The original name with `refield!`.
    let config = refield!(NestedAlias { ..raw() });
    assert_eq!(config.port, 8080);

    // The alias of an alias, by its name and by its path.
    let config = refield!(ChainedAlias { ..raw() });
    assert_eq!(config.port, 8080);
    let config = refield!(alias_scope::chain::ChainedAlias { raw().., port: 1 });
    assert_eq!(config.port, 1);

    // An alias that is reexported under another name.
    let config = refield!(ReexportedAlias { ..raw() });
    assert_eq!(config.host, "nested");
}

// ---------------------------------------------------------------------------
// A renamed alias with a generic argument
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
    // `GenTarget` is not imported. The alias alone says that the generic argument is `u32`,
    // which is also the type of the literal `7`.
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

    // The same with the companion macro, which is imported together with the alias.
    use specialized_alias::U32Alias;
    let target = U32Alias! { v: 9 };
    let value: u32 = target.v;
    assert_eq!(value, 9);
}

// ---------------------------------------------------------------------------
// Type aliases with `#[cfg_attr(...)]` and with a restricted visibility
// ---------------------------------------------------------------------------

pub(crate) trait AliasAttrAssoc {
    type Config;
}

pub(crate) struct AliasAttrService;

impl AliasAttrAssoc for AliasAttrService {
    type Config = ServiceConfig;
}

// `#[refieldable]` can be in a `cfg_attr`.
#[cfg_attr(all(), refieldable(as = ServiceConfig))]
pub(crate) type CfgAttrAlias = <AliasAttrService as AliasAttrAssoc>::Config;

// The argument can be in a `#[refield(...)]`, like that of a struct.
#[refieldable]
#[cfg_attr(all(), refield(as = ServiceConfig))]
pub(crate) type AttributeAlias = <AliasAttrService as AliasAttrAssoc>::Config;

// The companion macro has the same visibility as the alias.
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

    let config = refield!(AttributeAlias { ..config });
    assert_eq!(config.port, 3);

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
