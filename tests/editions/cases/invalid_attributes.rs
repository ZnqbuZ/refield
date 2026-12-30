//! An invalid attribute on an item is reported once. The constructions that need the item cause
//! no errors because of it. With `--cfg invalid`, the attributes of all items are invalid. With
//! `--cfg beside`, there is also an error in a construction itself, which is still reported. With
//! `--cfg unsupported`, there are items that cannot have an attribute.
#![allow(dead_code)]
use refield::{Refield, refield, refieldable};

struct Raw {
    a: u8,
    b: String,
}

fn raw() -> Raw {
    Raw { a: 1, b: String::new() }
}

#[derive(Refield)]
struct Derived {
    #[cfg_attr(invalid, refield(unknown_on_a_field))]
    a: u8,
    b: String,
}

#[cfg_attr(not(invalid), refieldable)]
#[cfg_attr(invalid, refieldable(unknown_on_a_struct))]
struct Annotated {
    a: u8,
    #[cfg_attr(invalid, refield(unknown_on_another_field))]
    b: String,
}

mod exported {
    #[derive(refield::Refield)]
    pub struct Generic<T> {
        #[cfg_attr(invalid, refield(ref = "not a bool"))]
        pub a: T,
        pub b: String,
    }
}

// The type of a field determines the generic argument, and other fields are written.
#[derive(Refield)]
struct Deciding<T> {
    #[cfg_attr(invalid, refield(unknown_that_decides))]
    a: T,
    c: u8,
}

fn deciding() -> u8 {
    let c = 4;
    let chosen = refield!(Deciding { raw().., c });
    let _ = chosen.a;
    let c = 5;
    refield!(Deciding { a: chosen.c, #[cfg(all())] c }).c
}

#[derive(Refield)]
struct Constant {
    #[cfg_attr(invalid, refield(unknown_in_a_constant))]
    #[refield(default = const { 1 })]
    a: u8,
}

const CONSTANT: Constant = refield!(Constant {});

#[cfg(beside)]
fn beside(place: Raw) {
    #[derive(Refield)]
    struct Beside {
        #[refield(unknown_beside)]
        a: u8,
        b: String,
    }
    let _ = refield!(Beside { b: 1, ..place });
}

#[cfg_attr(not(invalid), refieldable)]
#[cfg_attr(invalid, refieldable(unknown_on_an_alias))]
type Alias = Derived;

trait Associated {
    type Type;
}

impl Associated for Raw {
    type Type = Derived;
}

#[cfg_attr(not(invalid), refieldable(as = Derived))]
#[cfg_attr(invalid, refieldable(as = Derived, unknown_next_to_as))]
type Assoc = <Raw as Associated>::Type;

#[cfg_attr(not(invalid), refieldable)]
#[cfg_attr(invalid, refieldable(unknown_on_an_impl))]
impl Derived {
    fn new(a: u8) -> Self {
        refield!(Self { raw().., a })
    }
}

// Items that `#[refieldable]` does not support. The `#[refield(default)]` in the enum causes no error
// of its own.
#[cfg(unsupported)]
#[refieldable(ref)]
enum Unsupported {
    A(#[refield(default)] u8),
}

#[cfg(unsupported)]
#[refieldable]
fn unsupported() {}

fn main() {
    let place = raw();
    assert_eq!(refield!(Derived { a: 2, ..place }).a, 2);
    assert_eq!(Derived! { raw().., #[cfg(all())] a: 3 }.a, 3);
    assert_eq!(refield!(Alias { ..raw() }).a, 1);
    assert_eq!(refield!(Assoc { ..raw() }).a, 1);
    assert_eq!(refield!(Annotated { ..raw() }).b, "");
    assert_eq!(refield!(exported::Generic::<u8> { ..raw() }).a, 1);
    assert_eq!(Derived::new(2).a, 2);
    assert_eq!((deciding(), CONSTANT.a), (5, 1));
    println!("invalid attributes ok");
}
