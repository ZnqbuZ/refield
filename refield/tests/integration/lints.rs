//! Lints in the generated code.

use super::*;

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
// `#[forbid(deprecated)]` survives a clean schema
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
