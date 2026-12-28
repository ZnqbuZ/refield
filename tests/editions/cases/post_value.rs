//! A value such as `raw()` can only be written last, as `..raw()`, if there are no written
//! fields.
#![allow(dead_code)]
use refield::{Refield, refield};

struct Raw {
    a: u32,
    b: u32,
}

fn raw() -> Raw {
    Raw { a: 1, b: 2 }
}

#[derive(Refield, Debug, PartialEq)]
struct Pair {
    a: u32,
    b: u32,
}

fn main() {
    assert_eq!(refield!(Pair { ..raw() }), Pair { a: 1, b: 2 });
    assert_eq!(Pair! { ..raw() }, Pair { a: 1, b: 2 });
    assert_eq!(refield!(Pair { ..Raw { a: 3, b: 4 } }), Pair { a: 3, b: 4 });
    #[cfg(fields)]
    let _ = refield!(Pair { a: 1, ..raw() });
    // `*boxed` is a value like any other operation, while `boxed` is a name, which can be
    // written last.
    let boxed = Box::new(raw());
    assert_eq!(refield!(Pair { a: 1, ..boxed }), Pair { a: 1, b: 2 });
    #[cfg(dereference)]
    let _ = refield!(Pair { a: 1, ..*boxed });
    #[cfg(misplaced)]
    let _ = refield!(Pair { a: 1, raw().. });
    println!("post_value ok");
}
