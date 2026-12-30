//! Lints in the generated code.

use super::*;

/// The generated methods return the types of the fields, and have the bounds of the defaults. Both
/// can be private to this module. The methods contain no `allow` for that, which would be an error
/// here (E0453).
#[forbid(private_interfaces, private_bounds)]
mod private_interfaces {
    #[derive(Debug, Default, PartialEq, Eq)]
    struct PrivateFieldType(pub u8);

    trait PrivateTrait {
        const VALUE: Self;
    }

    impl PrivateTrait for u8 {
        const VALUE: Self = 1;
    }

    #[derive(refield::Refield, Debug, PartialEq, Eq)]
    pub struct PubStructWithPrivateField {
        #[refield(default = PrivateFieldType(7))]
        secret: PrivateFieldType,
    }

    #[derive(refield::Refield)]
    pub struct PubStructWithPrivateBound<T> {
        #[refield(default(where T: PrivateTrait || T::VALUE))]
        pub value: T,
    }

    pub fn build_bounded() -> PubStructWithPrivateBound<u8> {
        refield::refield!(PubStructWithPrivateBound {})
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
        // The type of the field is private, so its value can only be written in this module.
        refield::refield!(PubStructWithPrivateField {
            secret: PrivateFieldType::default(),
        })
    }
}

/// The structs are never constructed with `refield!`, so the generated macros and methods are
/// not used. This must not cause a warning. Since `forbid` does not allow any `allow(unused)`,
/// the generated code cannot just disable the lint.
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

/// Lint attributes on the struct or on a field also apply to the generated methods for the
/// defaults.
#[deny(clippy::type_complexity, deprecated)]
mod lint_levels {
    use refield::{Refield, refield, refieldable};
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
        // The generated method returns `Old`, which is deprecated.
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

    #[deprecated]
    #[derive(Refield)]
    struct OldConfig;

    trait Build {
        type Config;
        fn build() -> [Self::Config; 2];
    }

    #[refieldable]
    impl Build for AtTheField {
        #[allow(deprecated)]
        type Config = OldConfig;

        fn build() -> [Self::Config; 2] {
            [
                refield!(Self::Config {}),
                refield!(<Self as Build>::Config {}),
            ]
        }
    }

    #[test]
    fn a_deprecated_struct_can_be_allowed_at_an_associated_type() {
        // The constructions do not mention the struct.
        assert_eq!(AtTheField::build().len(), 2);
    }

    // The generated method returns the type of the field, which is too complex for Clippy. The
    // attribute on the field is enough for both.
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
fn private_types_need_no_allow() {
    assert_eq!(private_interfaces::value(&private_interfaces::build(1)), 1);
    assert_eq!(
        private_interfaces::value(&private_interfaces::build_default()),
        7
    );

    // A written field is used instead of the default.
    assert_eq!(
        private_interfaces::value(&private_interfaces::build_explicit()),
        0
    );
    assert_eq!(private_interfaces::build_bounded().value, 1);
}

// ---------------------------------------------------------------------------
// A struct without deprecated fields in `#[forbid(deprecated)]`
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

    // The generated code only contains `#[allow(deprecated)]` for a deprecated field. This
    // struct has none, so it can be constructed where an `allow` would be an error.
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
