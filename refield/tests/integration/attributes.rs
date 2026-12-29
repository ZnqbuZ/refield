//! Attributes on structs and on written fields, such as `#[cfg(...)]`.

use super::*;

// ---------------------------------------------------------------------------
// Conditional compilation (`#[cfg]`, `#[cfg_attr]`), deprecated, hygiene
// ---------------------------------------------------------------------------

mod reexport {
    pub use refield::*;
}

#[reexport::refieldable]
#[derive(Debug, PartialEq, Eq)]
struct CfgTarget {
    #[cfg(any())]
    #[refield(invalid_attr)]
    removed: NonExistentType,
    #[cfg_attr(all(), refield(default = 11))]
    active: i32,
    #[allow(non_snake_case)]
    __refield_source: i32,
    r#type: String,
}

#[reexport::refieldable]
#[cfg(any())]
struct RemovedStruct {
    field: NonExistentType,
}

#[reexport::refieldable]
#[cfg(any())]
type RemovedAlias = NonExistentType;

#[derive(Refield, Debug, PartialEq, Eq)]
struct DeprecatedTarget {
    #[deprecated(note = "legacy field")]
    old: i32,
    current: i32,
}

// Only a use of the struct is one, not its definition.
#[deny(deprecated)]
mod deprecated_struct {
    #[derive(refield::Refield, Debug, PartialEq, Eq)]
    #[deprecated]
    pub struct Retired {
        #[refield(default = 2)]
        pub value: u8,
    }
}

#[test]
#[allow(deprecated)]
fn a_deprecated_struct_can_be_constructed() {
    use deprecated_struct::Retired;
    struct Raw {
        value: u8,
    }
    let retired = refield!(Retired { ..Raw { value: 1 } });
    assert_eq!(retired, Retired { value: 1 });
    assert_eq!(refield!(Retired {}), Retired { value: 2 });
}

#[test]
#[deny(deprecated)]
fn cfg_deprecated_raw_idents_and_hygiene_work() {
    struct CfgRaw {
        __refield_source: i32,
        r#type: String,
    }
    let raw = CfgRaw {
        __refield_source: 22,
        r#type: "keyword".into(),
    };
    let target = reexport::refield!(CfgTarget { active: _, ..raw });
    assert_eq!(
        target,
        CfgTarget {
            active: 11,
            __refield_source: 22,
            r#type: "keyword".into(),
        }
    );

    // Automatic transfer of a `#[deprecated]` field does not trigger `deprecated` lint under `#[deny(deprecated)]`.
    #[allow(dead_code)]
    struct DepRaw {
        old: i32,
        current: i32,
    }
    let dep = refield!(DeprecatedTarget {
        DepRaw { old: 1, current: 2 }..,
        current: 5,
    });
    assert_eq!(dep.current, 5);
}

// ---------------------------------------------------------------------------
// Attributes of a struct as arguments of `#[refieldable]`
// ---------------------------------------------------------------------------

#[refieldable(ref)]
#[derive(Debug, PartialEq, Eq)]
struct AttributeMacroArgsTarget<'a> {
    name: &'a str,
    ports: &'a [u16],
}

#[test]
fn struct_level_attributes_are_accepted_as_attribute_macro_arguments() {
    struct Raw {
        name: String,
        ports: Vec<u16>,
    }
    let raw = Raw {
        name: "macro".into(),
        ports: vec![80, 443],
    };
    let target = refield!(AttributeMacroArgsTarget { ..raw });
    assert_eq!((target.name, target.ports), (&*raw.name, &*raw.ports));
}

#[refieldable]
#[refield(ref)]
struct AttributedArgsTarget<'a> {
    name: &'a str,
}

#[test]
fn attributes_on_the_struct_add_to_the_arguments_of_the_attribute_macro() {
    struct Raw {
        name: String,
    }
    let raw = Raw {
        name: "borrowed".into(),
    };
    assert_eq!(refield!(AttributedArgsTarget { ..raw }).name, raw.name);
}

// ---------------------------------------------------------------------------
// `cfg` on explicit fields selects the automatic field instead
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct CfgFieldTarget {
    value: u8,
    other: u8,
}

#[allow(dead_code)]
struct CfgFieldRaw {
    value: u8,
    other: u8,
}

#[test]
fn cfg_disabled_explicit_fields_let_the_automatic_field_apply() {
    // The explicit `value` is stripped, so the automatic extraction fills it
    // from `raw`; `other` keeps its explicit value.
    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 7, other: 0 }..,
        #[cfg(any())]
        value: 200,
        other: 5,
    });
    assert_eq!(target, CfgFieldTarget { value: 7, other: 5 });

    // The enabled branch wins and suppresses the automatic field.
    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 7, other: 1 }..,
        #[cfg(all())]
        value: 9,
    });
    assert_eq!(target, CfgFieldTarget { value: 9, other: 1 });
}

#[test]
fn mutually_exclusive_explicit_candidates_keep_one_initializer() {
    // Both candidates are `cfg`-gated on the same predicate; exactly one
    // survives stripping and the automatic field must not appear at all.
    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 7, other: 2 }..,
        #[cfg(all())]
        value: 10,
        #[cfg(any())]
        value: 20,
    });
    assert_eq!(
        target,
        CfgFieldTarget {
            value: 10,
            other: 2
        }
    );
}

#[test]
fn cfg_attr_cfg_on_an_explicit_field_is_honored() {
    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 5, other: 3 }..,
        #[cfg_attr(all(), cfg(any()))]
        value: 100,
    });
    assert_eq!(target, CfgFieldTarget { value: 5, other: 3 });

    let target = refield!(CfgFieldTarget {
        CfgFieldRaw { value: 5, other: 3 }..,
        #[cfg_attr(any(), cfg(any()))]
        value: 100,
    });
    assert_eq!(
        target,
        CfgFieldTarget {
            value: 100,
            other: 3
        }
    );
}

#[test]
fn cfg_explicit_field_with_a_value_source_stays_single_evaluation() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let make_raw = || {
        log.borrow_mut().push("rest");
        CfgFieldRaw { value: 7, other: 1 }
    };
    let target = refield!(CfgFieldTarget {
        make_raw()..,
        #[cfg(any())]
        value: {
            log.borrow_mut().push("explicit value");
            100
        },
        other: {
            log.borrow_mut().push("explicit other");
            5
        },
    });
    assert_eq!(target, CfgFieldTarget { value: 7, other: 5 });
    assert_eq!(*log.borrow(), vec!["rest", "explicit other"]);

    // With both explicit entries active the value source is still evaluated
    // exactly once, before the explicit fields.
    log.borrow_mut().clear();
    let target = refield!(CfgFieldTarget {
        make_raw()..,
        #[cfg(all())]
        value: {
            log.borrow_mut().push("explicit value");
            100
        },
        other: {
            log.borrow_mut().push("explicit other");
            5
        },
    });
    assert_eq!(
        target,
        CfgFieldTarget {
            value: 100,
            other: 5
        }
    );
    assert_eq!(
        *log.borrow(),
        vec!["rest", "explicit value", "explicit other"]
    );
}

// ---------------------------------------------------------------------------
// Explicit field attributes are processed by the compiler first
//
// A written field carrying any attribute routes the construction through a
// carrier struct, so `rustc` itself strips disabled fields and expands
// `cfg_attr` before the macro decides which automatic fields to emit.
// ---------------------------------------------------------------------------

#[derive(Refield, Debug, PartialEq, Eq)]
struct PreparedTarget {
    value: u8,
    other: u8,
    converted: u8,
}

#[allow(dead_code)]
struct PreparedRaw {
    value: u8,
    other: u8,
    converted: u8,
}

fn prepared_raw() -> PreparedRaw {
    PreparedRaw {
        value: 7,
        other: 0,
        converted: 3,
    }
}

#[test]
fn disabled_explicit_fields_never_leak_their_expressions() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        // The disabled field names both an undefined macro and an unresolved
        // name; neither may reach the final expansion.
        #[cfg(any())]
        value: undefined_macro!(missing_name),
        #[cfg(any())]
        converted: missing_name + 1,
        other: 5,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 7,
            other: 5,
            converted: 3,
        }
    );
}

#[test]
fn attributes_inside_the_value_of_an_attributed_entry_are_its_own() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg(all())]
        value: {
            #[cfg(any())]
            let value = 1;
            #[cfg(all())]
            let value = 2;
            value
        },
    });
    assert_eq!(target.value, 2);
}

#[test]
fn attributed_constructions_of_one_struct_can_be_nested() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg(all())]
        other: refield!(PreparedTarget {
            prepared_raw()..,
            #[cfg(any())]
            other: 10,
            #[cfg(all())]
            other: refield!(PreparedTarget {
                prepared_raw()..,
                #[cfg(all())]
                other: 20,
            })
            .other,
        })
        .other,
    });
    assert_eq!((target.value, target.other), (7, 20));
}

#[test]
fn nested_cfg_attr_and_multiple_cfg_predicates_follow_rustc() {
    // A nested `cfg_attr` is expanded recursively by the compiler.
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg_attr(all(), cfg_attr(all(), cfg(any())))]
        value: 100,
        #[cfg_attr(all(), cfg(any()))]
        converted: 200,
        #[cfg(all())]
        #[cfg(any())]
        other: 300,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 7,
            other: 0,
            converted: 3
        }
    );

    // A true `cfg_attr` that expands to a true `cfg` keeps the field.
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg_attr(all(), cfg(all()))]
        value: 100,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 100,
            other: 0,
            converted: 3,
        }
    );
}

#[test]
fn mutually_exclusive_cfg_attr_candidates_keep_one_initializer() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg_attr(all(), cfg(all()))]
        value: 10,
        #[cfg_attr(all(), cfg(any()))]
        value: 20,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 10,
            other: 0,
            converted: 3,
        }
    );
}

#[test]
#[deny(unused_variables)]
fn non_cfg_attributes_reach_the_kept_initializer() {
    // `cfg_attr` expands to a lint attribute, which must still apply to the
    // kept field's expression after the carrier is discarded.
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg_attr(all(), allow(unused_variables))]
        value: {
            let unused = 1;
            42
        },
        other: 1,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 42,
            other: 1,
            converted: 3,
        }
    );
}

// The same attribute handling applies when the construction does not come
// through `refield!`: direct companion calls, annotated aliases, and the
// `Self`/associated-type spellings of an `#[refieldable] impl`.

#[refieldable]
type PreparedAlias = PreparedTarget;

trait PreparedBuilder {
    type Config;
    fn build(raw: PreparedRaw) -> Self::Config;
}

struct PreparedService;

#[refieldable]
impl PreparedBuilder for PreparedService {
    type Config = PreparedTarget;

    fn build(raw: PreparedRaw) -> Self::Config {
        refield!(Self::Config {
            #[cfg(any())]
            value: 100,
            other: 8,
            ..raw
        })
    }
}

#[test]
fn every_construction_entry_processes_attributes_the_same_way() {
    let direct = PreparedTarget! {
        prepared_raw()..,
        #[cfg(any())]
        value: 100,
        other: 2,
    };
    assert_eq!(
        direct,
        PreparedTarget {
            value: 7,
            other: 2,
            converted: 3
        }
    );

    let alias = PreparedAlias! {
        prepared_raw()..,
        #[cfg(any())]
        value: 100,
    };
    assert_eq!(
        alias,
        PreparedTarget {
            value: 7,
            other: 0,
            converted: 3
        }
    );

    let via_refield = refield!(PreparedAlias as PreparedTarget {
        prepared_raw()..,
        #[cfg(any())]
        value: 100,
    });
    assert_eq!(
        via_refield,
        PreparedTarget {
            value: 7,
            other: 0,
            converted: 3
        }
    );

    let via_self = PreparedService::build(prepared_raw());
    assert_eq!(
        via_self,
        PreparedTarget {
            value: 7,
            other: 8,
            converted: 3
        }
    );

    let via_assoc = refield!(<PreparedService as PreparedBuilder>::Config as PreparedTarget {
        prepared_raw()..,
        #[cfg(any())]
        value: 100,
        other: 9,
    });
    assert_eq!(
        via_assoc,
        PreparedTarget {
            value: 7,
            other: 9,
            converted: 3
        }
    );
}

mod prepared_flow {
    use super::{PreparedRaw, PreparedTarget};
    use refield::refield;

    // The control flow below runs inside the field expression, so the helper
    // reuses the caller's local variables, `?`, `return`, and labels.
    pub fn try_build(raw: PreparedRaw, fail: bool) -> Result<PreparedTarget, &'static str> {
        let base: u8 = if fail { Err("failed")? } else { 10 };
        Ok(refield!(PreparedTarget {
            #[cfg(all())]
            value: {
                let parsed: u8 = "5".parse().map_err(|_| "parse")?;
                parsed + base
            },
            ..raw
        }))
    }

    pub fn early_return(raw: PreparedRaw, early: bool) -> PreparedTarget {
        refield!(PreparedTarget {
            #[cfg(all())]
            value: if early {
                return PreparedTarget {
                    value: 99,
                    other: 0,
                    converted: 0,
                };
            } else {
                1
            },
            ..raw
        })
    }

    #[allow(unreachable_code)]
    pub fn break_with_label(raw: PreparedRaw) -> PreparedTarget {
        // A labeled block: the written field expression breaks out of it and
        // the `..source` is never reached.
        'outer: {
            refield!(PreparedTarget {
                #[cfg(all())]
                value: break 'outer PreparedTarget {
                    value: raw.value + 50,
                    other: raw.other,
                    converted: raw.converted,
                },
                ..raw
            })
        }
    }

    // `const` helpers and the carrier both work in a `const fn`.
    pub const fn build_const(raw: PreparedRaw) -> PreparedTarget {
        refield!(PreparedTarget {
            #[cfg(all())]
            value: raw.value + 10,
            ..raw
        })
    }

    pub async fn bump(value: u8) -> u8 {
        value + 1
    }

    pub async fn build_async(raw: PreparedRaw) -> PreparedTarget {
        refield!(PreparedTarget {
            #[cfg(all())]
            value: bump(raw.value).await,
            ..raw
        })
    }
}

#[test]
fn attributes_leave_question_mark_return_break_and_const_working() {
    let raw = prepared_raw();
    assert_eq!(
        prepared_flow::try_build(raw, false).unwrap(),
        PreparedTarget {
            value: 15,
            other: 0,
            converted: 3
        }
    );
    assert!(prepared_flow::try_build(prepared_raw(), true).is_err());
    assert_eq!(
        prepared_flow::early_return(prepared_raw(), true),
        PreparedTarget {
            value: 99,
            other: 0,
            converted: 0
        }
    );
    assert_eq!(
        prepared_flow::break_with_label(prepared_raw()),
        PreparedTarget {
            value: 57,
            other: 0,
            converted: 3
        }
    );
    const CONST_BUILT: PreparedTarget = prepared_flow::build_const(PreparedRaw {
        value: 1,
        other: 2,
        converted: 3,
    });
    assert_eq!(
        CONST_BUILT,
        PreparedTarget {
            value: 11,
            other: 2,
            converted: 3
        }
    );
}

#[test]
fn attributes_work_across_await_points() {
    let target = block_on(prepared_flow::build_async(prepared_raw()));
    assert_eq!(
        target,
        PreparedTarget {
            value: 8,
            other: 0,
            converted: 3,
        }
    );
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct PreparedInner {
    value: u8,
}

#[test]
fn a_kept_expression_may_contain_other_macros() {
    // The kept expression is not expanded by `refield!` itself; nested macros
    // expand at the original position, where `inner` is in scope.
    let inner = PreparedInner { value: 4 };
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg(all())]
        value: refield!(PreparedInner { ..inner }).value + stringify!(nested).len() as u8,
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 10,
            other: 0,
            converted: 3,
        }
    );
}

#[test]
fn a_kept_expression_may_define_and_call_dollar_macros() {
    // A `macro_rules!` written inside a kept expression uses `$` tokens that
    // belong to the user's macro, not to the prepared callback that rebuilds
    // the construction. Both an attributed field expression and a value
    // source block are covered here, so the escaping applies to the whole
    // final expression.
    let target = refield!(PreparedTarget {
        {
            macro_rules! count {
                ($($value:expr),*) => {{
                    let mut total = 0;
                    $(total += $value;)*
                    total
                }};
            }
            PreparedRaw {
                value: 0,
                other: count!(4, 5),
                converted: 3,
            }
        }..,
        #[cfg(all())]
        value: {
            macro_rules! sum {
                ($($value:expr),*) => { 0 $(+ $value)* };
            }
            sum!(1, 2, 3)
        },
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 6,
            other: 9,
            converted: 3,
        }
    );
}

#[test]
fn a_disabled_field_does_not_expand_its_compile_error() {
    let target = refield!(PreparedTarget {
        prepared_raw()..,
        #[cfg(any())]
        value: compile_error!("the disabled field must be stripped before expansion"),
    });
    assert_eq!(
        target,
        PreparedTarget {
            value: 7,
            other: 0,
            converted: 3
        }
    );
}

#[test]
fn prepared_carriers_work_in_a_no_std_crate() {
    let model = models::build_prepared(models::PreparedRaw { value: 4, other: 9 });
    assert_eq!(model, models::PreparedModel { value: 4, other: 9 });
}

#[test]
fn facade_only_dependency_prepares_attributed_fields() {
    let target =
        refield_test_facade_consumer::build_with_attribute(refield_test_facade_consumer::Raw {
            value: 6,
        });
    assert_eq!(target, refield_test_facade_consumer::Target { value: 6 });
}
