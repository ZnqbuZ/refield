//! `for<X>` writes every field that fits.

use super::*;

struct Raw {
    old_host: &'static str,
    old_max_size: u8,
    ttl: u8,
    spare: NonClone,
}

fn raw() -> Raw {
    Raw {
        old_host: "host",
        old_max_size: 2,
        ttl: 3,
        spare: NonClone("spare".into()),
    }
}

#[refieldable]
#[derive(Debug, PartialEq, Eq)]
struct Target {
    new_host: String,
    new_max_size: u32,
    ttl: u8,
    #[refield(default = 7)]
    cache_hits: u8,
    #[refield(default)]
    cache_misses: u8,
}

fn target(new_host: &str, new_max_size: u32) -> Target {
    Target {
        new_host: new_host.into(),
        new_max_size,
        ttl: 3,
        cache_hits: 7,
        cache_misses: 0,
    }
}

#[test]
fn each_field_gets_its_own_name_and_type() {
    let raw = raw();
    let built = refield!(Target {
        for<X> new_X: raw.old_X.into(),
        for<X> cache_X: _,
        ..raw
    });
    assert_eq!(built, target("host", 2));
    assert_eq!(raw.spare, NonClone("spare".into()));
}

#[test]
fn an_own_entry_takes_precedence_wherever_it_is() {
    let raw = raw();
    let built = Target! {
        raw..,
        for<X> new_X: raw.old_X.into(),
        new_max_size: 9,
        for<X> cache_X: _,
    };
    assert_eq!(built, target("host", 9));
}

#[test]
fn attributes_apply_to_every_field() {
    let raw = raw();
    let built = refield!(Target {
        #[cfg(any())]
        new_host: "never".into(),
        #[cfg(any())]
        for<X> nothing_X: missing.X,
        #[cfg(all())]
        for<X> new_X: raw.old_X.into(),
        for<X> cache_X: _,
        ..raw
    });
    assert_eq!(built, target("host", 2));
}

macro_rules! renamed {
    ($Target:ident, $raw:expr, $prefix:ident) => {{
        let raw = $raw;
        refield!($Target { raw.., for<X> new_X: raw.old_X.into(), for<X> cache_X: _ })
    }};
}

#[refieldable]
impl Target {
    fn build(raw: &Raw) -> Self {
        refield!(Self { for<X> new_X: raw.old_X.into(), for<X> cache_X: _, ..raw })
    }
}

#[test]
fn it_works_in_macros_and_for_self() {
    assert_eq!(renamed!(Target, raw(), old), target("host", 2));
    assert_eq!(Target::build(&raw()), target("host", 2));
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct Parsed {
    a: u8,
    b: i64,
}

#[test]
fn the_value_is_any_expression_evaluated_for_each_field() {
    struct Text {
        a: &'static str,
        b: &'static str,
    }

    fn parse(raw: &Text, calls: &Cell<u8>) -> Result<Parsed, String> {
        Ok(refield!(Parsed {
            for<NAME> NAME: {
                calls.set(calls.get() + 1);
                let NAME = raw.NAME.trim();
                NAME.parse().map_err(|_| format!("{} = {:?}", stringify!(NAME), raw.NAME))?
            },
        }))
    }

    let calls = Cell::new(0);
    let raw = Text { a: "1 ", b: "-2" };
    assert_eq!(parse(&raw, &calls), Ok(Parsed { a: 1, b: -2 }));
    assert_eq!(calls.take(), 2);
    let raw = Text { a: "1", b: "x" };
    assert_eq!(parse(&raw, &calls), Err("b = \"x\"".into()));
}

#[test]
fn an_entry_is_evaluated_where_it_is_written_in_declaration_order() {
    #[derive(Refield)]
    struct Declared {
        c: &'static str,
        a: &'static str,
        b: &'static str,
    }

    let log = RefCell::new(Vec::new());
    let note = |event| {
        log.borrow_mut().push(event);
        event
    };
    let first = refield!(Declared { for<X> X: note(stringify!(X)), a: note("own") });
    assert_eq!(log.take(), ["c", "b", "own"]);
    let last = refield!(Declared { a: note("own"), for<X> X: note(stringify!(X)) });
    assert_eq!(log.take(), ["own", "c", "b"]);
    assert_eq!((first.c, first.a, first.b), (last.c, last.a, last.b));
}

#[test]
fn an_entry_can_move_what_the_ones_before_it_borrow() {
    #[derive(Refield)]
    struct Counted {
        len: usize,
        new_a: String,
    }

    struct Raw {
        old_a: String,
    }

    let raw = Raw {
        old_a: "abc".into(),
    };
    let counted = refield!(Counted { len: raw.old_a.len(), for<X> new_X: raw.old_X });
    assert_eq!((counted.len, &*counted.new_a), (3, "abc"));
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct Pair(u16, u16);

#[derive(Refield, Debug, PartialEq, Eq)]
struct Pairs {
    r#in: Pair,
    out: Pair,
}

#[test]
fn it_nests_and_names_tuple_fields_and_keywords() {
    struct Raw {
        r#in: (u8, u8),
        out: (u8, u8),
    }
    let raw = Raw {
        r#in: (1, 2),
        out: (3, 4),
    };
    let pairs = refield!(Pairs { for<X> X: refield!(Pair { for<I> I: raw.X.I.into() }) });
    assert_eq!(
        pairs,
        Pairs {
            r#in: Pair(1, 2),
            out: Pair(3, 4)
        }
    );
}

#[test]
fn a_number_in_a_name_is_taken_as_it_is_written() {
    #[derive(Refield)]
    struct Days {
        day_01: String,
        day_1: String,
    }

    let days = refield!(Days { for<X> day_X: stringify!(X).into() });
    assert_eq!((&*days.day_01, &*days.day_1), ("01", "1"));
}

#[test]
fn a_shorthand_takes_the_locals_of_the_same_names() {
    let (a, b) = (1, 2);
    assert_eq!(refield!(Parsed { for<X> X }), Parsed { a: 1, b: 2 });
}

const fn swapped(pair: Pair) -> Parsed {
    refield!(Parsed { a: pair.1 as u8, for<X> X: pair.0 as _ })
}

#[test]
fn it_works_in_const_contexts() {
    const SWAPPED: Parsed = swapped(Pair(1, 2));
    assert_eq!(SWAPPED, Parsed { a: 2, b: 1 });
}
