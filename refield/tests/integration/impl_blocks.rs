//! `refield!(Self { ... })` in an `impl` block with `#[refieldable]`.

use super::*;

// ---------------------------------------------------------------------------
// `refield!(Self { ... })` in the arguments of other macros, and traits with the same names
// ---------------------------------------------------------------------------

// `#[refieldable]` does not change the methods in an `impl` block. So another macro, such as
// `stringify!`, receives a `refield!` in its arguments exactly as the user has written it.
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

// Expands to its arguments.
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

// The associated type of the block is also found if another macro contains the construction.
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

    // This method contains the construction in another macro.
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

// Two traits that have an associated type with the same name.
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
        // `TraitTwo::Output` is another struct than the `Output` of this block, so its schema
        // has to be written.
        let _other = refield!(<Self as TraitTwo>::Output as OtherServiceConfig {
            port: raw.port,
            host: raw.host.clone(),
        });
        // The `Output` of this block needs no schema.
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
    // The type `Output` of `TraitTwo` is really another struct.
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

// The compiler applies the `#[cfg_attr(...)]` on an associated type before `#[refieldable]`
// reads the block.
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
// Blocks for types that are no struct
// ---------------------------------------------------------------------------

trait Origin {
    fn origin() -> Self;
}

// A macro can annotate every block that it generates. It does not have to know which of the types
// are structs, or which blocks construct something.
macro_rules! origin {
    ($($Type:ty => $origin:expr;)*) => {
        $(
            #[refieldable]
            impl Origin for $Type {
                fn origin() -> Self {
                    $origin
                }
            }
        )*
    };
}

origin! {
    TransparentConfig => refield!(Self { port: 0, host: String::new() });
    (u8, u8) => (0, 0);
    Vec<u8> => Vec::new();
}

#[test]
fn every_impl_block_can_be_annotated() {
    let config = TransparentConfig {
        port: 0,
        host: String::new(),
    };
    assert_eq!(TransparentConfig::origin(), config);
    assert_eq!(<(u8, u8)>::origin(), (0, 0));
    assert_eq!(Vec::<u8>::origin(), []);
}

// ---------------------------------------------------------------------------
// More about `impl` blocks with `#[refieldable]`
// ---------------------------------------------------------------------------

// A `cfg_attr` can contain the `cfg` that disables a definition. The compiler removes the
// definition before `#[refieldable]` reads the block, so the type in it does not have to exist.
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

// In an `impl` block with `#[refieldable]`, `refield!` can also be written with a path, or be
// imported under another name.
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

// `refield!(Self { ... })` in an associated constant, in a `const` block, and in a closure. The
// closure is used as a function pointer, so it must not capture anything.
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

// An `impl` block in a method of another `impl` block. If it has `#[refieldable]`, `Self` is
// the type of the inner block. If it does not, `refield!` uses the schema of the outer block,
// which is right if both blocks are for the same type.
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
        // The inner block has `#[refieldable]`, so `Self` is `NestedInnerTarget`.
        #[allow(non_local_definitions)]
        #[refieldable]
        impl NestedInnerTarget {
            fn make(raw: NestedInnerRaw) -> Self {
                refield!(Self { ..raw })
            }
        }

        // The inner block has no `#[refieldable]`, but it is for the same type as the outer
        // one.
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
        // The same with a trait. The inner block is for the type of the outer one.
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
// A derive in an `impl` block with `#[refieldable]`
// ---------------------------------------------------------------------------

// `refield!(Self { ... })` calls a macro that `#[refieldable]` defines next to the block. The
// derive in a method must not define a macro with the same name, since `refield!` would call
// that one.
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

// The user can define a method with a name that looks like a generated one.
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
