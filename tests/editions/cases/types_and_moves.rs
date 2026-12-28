//! The types of written fields, and moves out of the source, for a source that is written first
//! or last, and for a name, a value, a box, and a reference.
#![allow(dead_code)]
use std::fmt::Display;
use refield::{Refield, refield};

struct Raw {
    n: u8,
    label: String,
    spare: String,
}

fn raw() -> Raw {
    Raw { n: 1, label: "label".into(), spare: "spare".into() }
}

#[derive(Refield)]
struct Coerced<'a> {
    n: u8,
    f: fn(&str) -> usize,
    text: &'a str,
    slice: &'a [u8],
    shown: Box<dyn Display>,
    label: String,
}

fn len(s: &str) -> usize {
    s.len()
}

#[derive(Refield)]
struct Generic<T, U = String> {
    n: u8,
    value: T,
    other: U,
}

fn main() {
    let owned = String::from("owned");
    let bytes = [1u8, 2, 3];

    // The type of each field is known, as in a struct literal. So the closure needs no
    // parameter types, `&String` becomes `&str`, `&[u8; 3]` becomes `&[u8]`, a function becomes
    // a function pointer, and `Box<i32>` becomes `Box<dyn Display>`.
    let place = raw();
    let a = refield!(Coerced { place.., f: |s| s.len(), text: &owned, slice: &bytes, shown: Box::new(1) });
    let place = raw();
    let b = refield!(Coerced { f: len, text: &owned, slice: &bytes, shown: Box::new("x"), ..place });
    let c = refield!(Coerced { raw().., f: |s| s.len() + 1, text: &owned, slice: &bytes, shown: Box::new(2.5) });
    assert_eq!(((a.f)("ab"), (b.f)("ab"), (c.f)("ab")), (2, 2, 3));
    assert_eq!((a.text, a.slice.len(), a.shown.to_string(), a.label.as_str()), ("owned", 3, "1".into(), "label"));

    // The written fields determine the generic arguments, also for `U`, which has a default.
    let g = refield!(Generic { raw().., value: 7u64, other: 'c' });
    let _: Generic<u64, char> = g;
    let place = raw();
    let g = refield!(Generic { value: "v", other: 1i8, ..place });
    let _: Generic<&str, i8> = g;

    // The source is written first, so the automatic fields are moved out of it first. The
    // written fields can still use the other fields of the source.
    let place = raw();
    let t = refield!(Coerced { place.., f: len, text: "t", slice: &[], shown: Box::new(place.spare) });
    assert_eq!((t.n, t.label.as_str(), t.shown.to_string()), (1, "label", "spare".to_string()));

    // The source is written last, so the written fields can borrow all of it.
    let place = raw();
    let described = |raw: &Raw| format!("{}/{}", raw.label, raw.spare);
    let t = refield!(Coerced { f: len, text: "t", slice: &[], shown: Box::new(described(&place)), ..place });
    assert_eq!(t.shown.to_string(), "label/spare");
    assert_eq!(place.spare, "spare");

    // Fields can be moved out of a box one by one. Behind a reference, they are copied.
    let boxed = Box::new(raw());
    let t = refield!(Coerced { boxed.., f: len, text: "t", slice: &[], shown: Box::new(0) });
    assert_eq!((t.label.as_str(), boxed.spare.as_str()), ("label", "spare"));
    #[derive(Refield)]
    struct Copied {
        n: u8,
        extra: u8,
    }
    let shared = raw();
    let r = &shared;
    let t = refield!(Copied { r.., extra: r.n + 1 });
    assert_eq!((t.n, t.extra), (1, 2));
    let t = refield!(Copied { &shared as &Raw.., extra: 5 });
    assert_eq!((t.n, t.extra), (1, 5));
    println!("types_and_moves ok");
}
