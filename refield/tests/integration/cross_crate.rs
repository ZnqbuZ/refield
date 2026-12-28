//! Structs from other modules and crates, and crates that know `refield` by another name.

use super::*;

// ---------------------------------------------------------------------------
// Structs from other places: before their definition, renamed, reexported, from another crate
// ---------------------------------------------------------------------------

mod vis_matrix {
    use refield::{Refield, refield};

    // The struct is defined further down in the same module.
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

    // Structs with `pub(super)` and `pub(crate)`, imported under other names.
    use vis_matrix::CrateStruct as LocalCrateAlias;
    use vis_matrix::SuperStruct as LocalSuperAlias;
    let raw = vis_matrix::Raw { a: 5, b: 6 };
    let s = refield!(LocalSuperAlias { a: 50, ..raw });
    let c = refield!(LocalCrateAlias { a: 60, ..raw });
    assert_eq!((s.a, s.b, c.a, c.b), (50, 6, 60, 6));

    // Structs that are defined in the body of a function, before and after the construction.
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

    // Structs from another crate: two with the same name in different modules, one from a
    // private module, one that is reexported under another name, and one from a glob import.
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
// The macros need no path to `refield`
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
// The same `macro_rules!` generates structs in two crates
// ---------------------------------------------------------------------------

mod generated_in_two_crates {
    use super::*;
    use refield_test_facade_consumer::generated;

    mod local {
        refield_test_facade_consumer::facade::generate!(u8);
    }

    // The structs in both crates consist of the same tokens, but each has a schema of its own.
    // The edition case `target_diagnostics` checks that they cannot be mixed up.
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
