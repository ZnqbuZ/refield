//! Written fields with attributes. Such a construction goes through a carrier (see `Prepare`),
//! but the source and the temporaries in the fields live as long as without it.
#![allow(dead_code)]
use refield::{Refield, refield};

#[derive(Clone, Copy)]
struct Raw {
    id: u32,
    text: &'static str,
}

#[derive(Refield)]
struct View<'a> {
    id: u32,
    text: &'a str,
}

fn raw() -> Raw {
    Raw { id: 1, text: "raw" }
}

fn main() {
    // The source is a block that borrows a temporary.
    let t = refield!(View { { &raw() }.., #[cfg(all())] id: 7 });
    assert_eq!((t.id, t.text), (7, "raw"));

    // The written fields borrow temporaries. The value is either bound by a `let`, or used in
    // the same statement.
    let place = raw();
    let a = refield!(View { place.., #[cfg(all())] text: &String::from("a") });
    let b = refield!(View { #[cfg(all())] text: &String::from("b"), ..place });
    let c = refield!(View { raw().., #[cfg(all())] text: &String::from("c") });
    // The value of the field is a block.
    let d = refield!(View { raw().., #[cfg(all())] text: { &String::from("d") } });
    assert_eq!((a.text, b.text, c.text, d.text), ("a", "b", "c", "d"));
    assert_eq!(refield!(View { raw().., #[cfg(all())] text: &String::from("ee") }).text.len(), 2);
    println!("attributed_fields ok");
}
