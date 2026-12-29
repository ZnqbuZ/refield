//! Type aliases with `#[refieldable]`, in place of the struct.

use super::*;

// ---------------------------------------------------------------------------
// `#[refieldable] type` aliases in nested modules, renames, and chains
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
// Generic specialization through a renamed alias without the target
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
// `#[refieldable] type` aliases: conditional attributes and visibility
// ---------------------------------------------------------------------------

pub(crate) trait AliasAttrAssoc {
    type Config;
}

pub(crate) struct AliasAttrService;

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
