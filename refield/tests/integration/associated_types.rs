//! Associated types, with the struct after `as` or in an `impl` block with `#[refieldable]`.

// The tests use `#[cfg(all())]` for a condition that is always true, about which Clippy
// complains.
#![allow(clippy::non_minimal_cfg)]

use super::*;

struct Service;

// An associated type with the schema after `as`.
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

    // The struct that the associated type stands for can also be named directly.
    let raw = ServiceRaw {
        port: 9090,
        host: "companion".into(),
    };
    let config = ServiceConfig! { ..raw };
    assert_eq!(config.port, 9090);
}

// In a generic function, the schema has to be written after `as`. The bound says that
// `T::Config` is `ServiceConfig`, so the result has the right type.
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

// In an `impl` block with `#[refieldable]`, `Self::Config` and `<Self as Trait>::Config` need
// no schema, because the block defines the type.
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

// The type of the block does not have to be a struct with a schema, since the constructions
// only use the associated type.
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
fn an_impl_block_finds_the_struct_of_its_associated_type() {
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

// An alias of an associated type, with the schema as an argument.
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

// A generic associated type in an `impl` block with `#[refieldable]`.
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
// Associated types with a `#[cfg(...)]`
// ---------------------------------------------------------------------------

/// An `impl` block can define an associated type more than once if a `cfg` disables all definitions
/// but one. The compiler removes the others before the macro looks for the struct, so the types in
/// them do not have to exist.
mod conditional_types {
    use super::*;

    trait Build {
        type Config;
        fn build(raw: ServiceRaw) -> Self::Config;
    }

    struct WithCfg;

    #[refieldable]
    impl Build for WithCfg {
        #[cfg(all())]
        type Config = ServiceConfig;
        #[cfg(not(all()))]
        type Config = NonExistentType;

        fn build(raw: ServiceRaw) -> Self::Config {
            let base = refield!(Self::Config {
                port: raw.port + 1,
                ..raw
            });
            refield!(<Self as Build>::Config { ..base })
        }
    }

    struct WithCfgAttr;

    #[refieldable]
    impl Build for WithCfgAttr {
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
    fn a_disabled_definition_does_not_exist() {
        for build in [WithCfg::build, WithCfgAttr::build] {
            let host = String::from("host");
            let raw = ServiceRaw {
                port: 1,
                host: host.clone(),
            };
            assert_eq!(build(raw), ServiceConfig { port: 2, host });
        }
    }

    trait Lend {
        type View<'a>;
        fn lend() -> [usize; 2];
    }

    #[derive(Refield)]
    struct View<'a> {
        text: &'a str,
    }

    #[refieldable]
    impl Lend for WithCfg {
        #[cfg(all())]
        type View<'a> = View<'a>;

        fn lend() -> [usize; 2] {
            let bound = refield!(Self::View {
                text: &String::from("bound")
            });
            let used = refield!(Self::View {
                text: &String::from("used")
            })
            .text
            .len();
            [bound.text.len(), used]
        }
    }

    #[test]
    fn temporaries_live_as_long_as_without_an_attribute() {
        assert_eq!(WithCfg::lend(), [5, 4]);
    }
}

// ---------------------------------------------------------------------------
// Associated types that are defined by `Self`
// ---------------------------------------------------------------------------

/// An associated type can be `Self`, or another type of the block. After `as`, these types can
/// be written as well.
mod types_of_the_block {
    use refield::{Refield, refield, refieldable};
    use std::ops::Add;

    #[derive(Refield, Debug, PartialEq)]
    struct Point<T> {
        x: T,
        y: T,
    }

    #[refieldable]
    impl<T: Add<Output = T>> Add for Point<T> {
        type Output = Self;

        fn add(self, other: Self) -> Self::Output {
            refield!(Self::Output {
                x: self.x + other.x,
                y: self.y + other.y,
            })
        }
    }

    trait Shape {
        type Corner;
        type Center;
        fn corner(self) -> Self::Corner;
        fn center(&self) -> Self::Center;
    }

    #[refieldable]
    impl Shape for Point<u8> {
        type Corner = Self::Center;
        type Center = Point<u8>;

        fn corner(self) -> Self::Corner {
            let corner = refield!(<Self>::Corner { ..self });
            refield!(Point<u8> as Self { ..corner })
        }

        fn center(&self) -> Self::Center {
            refield!(Point<u8> as Self::Corner { y: 0, ..self })
        }
    }

    #[test]
    fn they_are_found_through_each_other() {
        let point = || Point { x: 1, y: 2 };
        assert_eq!(point() + point(), Point { x: 2, y: 4 });
        assert_eq!(point().corner(), point());
        assert_eq!(point().center(), Point { x: 1, y: 0 });
    }
}

// ---------------------------------------------------------------------------
// The generic arguments of an associated type
// ---------------------------------------------------------------------------

/// A struct literal is written with the type that says which struct it is, as it is written in the
/// construction. So its generic arguments are known before the values of the fields, like in a
/// literal of plain Rust. Here, they are needed for the type of `text`, and for the coercions of
/// `value`.
mod generic_arguments {
    use refield::{Refield, refield, refieldable};
    use std::fmt::Display;

    #[derive(Refield)]
    struct Measured<T, V> {
        measure: fn(&T) -> usize,
        value: V,
    }

    struct Raw {
        value: &'static String,
    }

    type Unannotated = Measured<String, Box<dyn Display>>;

    trait Build {
        type Boxed;
        type Text;
        type Any<T, V>;

        fn boxed(value: u8) -> [Measured<String, Box<dyn Display>>; 4];
        fn text(raw: Raw) -> [Measured<String, &'static str>; 2];
        fn any() -> [Measured<String, u8>; 6];
    }

    #[refieldable]
    impl Build for u8 {
        // `Boxed` has no parameters. So nothing is left out in `<Self as Build>::Boxed`, although
        // `Any` has some.
        type Boxed = Self::Any<String, Box<dyn Display>>;
        type Text = Measured<String, &'static str>;
        type Any<T, V> = Measured<T, V>;

        fn boxed(value: u8) -> [Measured<String, Box<dyn Display>>; 4] {
            let value = || Box::new(value);
            let first = refield!(Self::Boxed {
                measure: |text| text.len(),
                value: value()
            });
            let second = refield!(<Self as Build>::Boxed {
                measure: |text| text.len(),
                value: value()
            });
            let third =
                refield!(Measured as Self::Boxed { measure: |text| text.len(), value: value() });
            let fourth =
                refield!(Unannotated as Self::Boxed { measure: |text| text.len(), value: value() });
            [first, second, third, fourth]
        }

        fn text(raw: Raw) -> [Measured<String, &'static str>; 2] {
            // The value of an automatic field is coerced as well, here from `&String` to `&str`.
            let first = refield!(Self::Text {
                measure: |text| text.len(),
                ..raw
            });
            let second = refield!(<Self as Build>::Text {
                measure: |text| text.len(),
                ..raw
            });
            [first, second]
        }

        fn any() -> [Measured<String, u8>; 6] {
            // The arguments are written in the construction.
            let first = refield!(Self::Any<String, _> { measure: |text| text.len(), value: 1 });
            let second =
                refield!(<Self as Build>::Any<String, u8> { measure: |text| text.len(), value: 1 });
            let third = refield!(Measured as Self::Any<String, u8> { measure: |text| text.len(), value: 1 });
            // They can also be left out, if the fields determine them.
            let measure = |text: &String| text.len();
            let fourth = refield!(Self::Any {
                measure,
                value: 1u8
            });
            let fifth = refield!(<Self as Build>::Any {
                measure,
                value: 1u8
            });
            let sixth = refield!(Measured as <Self as Build>::Any { measure, value: 1u8 });
            [first, second, third, fourth, fifth, sixth]
        }
    }

    #[test]
    fn they_apply_like_those_of_a_struct() {
        let text = String::from("abc");
        for built in u8::boxed(7) {
            assert_eq!((built.measure)(&text), 3);
            assert_eq!(built.value.to_string(), "7");
        }
        let value: &'static String = Box::leak(Box::new(String::from("text")));
        for built in u8::text(Raw { value }) {
            assert_eq!(((built.measure)(&text), built.value), (3, "text"));
        }
        for built in u8::any() {
            assert_eq!(((built.measure)(&text), built.value), (3, 1));
        }
        // The same if the type after `as` is not an associated type.
        let built = refield!(Unannotated as Measured<String, Box<dyn Display>> {
            measure: |text| text.len(),
            value: Box::new(7),
        });
        assert_eq!((built.measure)(&text), 3);
    }
}

/// If the generic arguments are left out, the compiler infers them. The macro cannot know how many
/// there are, because it finds the `Out` of the block also for the `Out` of another trait.
mod omitted_generic_arguments {
    use refield::{Refield, refield, refieldable};

    #[derive(Refield, Debug, PartialEq)]
    struct Array<T, const N: usize> {
        values: [T; N],
    }

    trait Named {
        type Out;
    }

    impl Named for u8 {
        type Out = Array<u8, 1>;
    }

    trait Build: Named {
        type Out<T, const N: usize>;
        fn build() -> (Array<u16, 3>, Array<u8, 1>);
    }

    #[refieldable]
    impl Build for u8 {
        type Out<T, const N: usize> = Array<T, N>;

        fn build() -> (Array<u16, 3>, Array<u8, 1>) {
            let own = refield!(<Self as Build>::Out { values: [1; 3] });
            let other = refield!(<Self as Named>::Out { values: [2; 1] });
            (own, other)
        }
    }

    #[test]
    fn they_are_inferred() {
        let (own, other) = u8::build();
        assert_eq!(own, Array { values: [1; 3] });
        assert_eq!(other, Array { values: [2; 1] });
    }
}

// ---------------------------------------------------------------------------
// A trait that is imported under another name
// ---------------------------------------------------------------------------

// `<Self as Trait>::Config` is found by the name `Config` alone, and `refield!` then checks
// that the types are the same. So it does not matter under which name the trait is imported.
use ServiceTrait as AliasedTrait;

struct RenamedTraitService;

#[refieldable]
impl ServiceTrait for RenamedTraitService {
    type Config = ServiceConfig;

    fn build(raw: ServiceRaw) -> Self::Config {
        // `AliasedTrait` is the trait of this block, `ServiceTrait`.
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
