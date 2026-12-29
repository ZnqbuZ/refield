//! Generic arguments, written or inferred.

use super::*;

// ---------------------------------------------------------------------------
// Generics, turbofish, `type` aliases, and `#[refieldable] impl` (`Self`)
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
// Schema identity: the requested type must own the schema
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
// Inference without an outer annotation and `Option` coercion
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
