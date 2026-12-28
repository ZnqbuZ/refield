//! An entry with `for<X>` writes every field with a name that fits. An error in one of these
//! fields points to the entry, and contains the name of the field.
#![allow(dead_code)]
use refield::{Refield, refield};

struct Raw {
    old_a: u8,
    old_b: u8,
    r#gen: u8,
    r#type: u8,
}

#[derive(Refield, Debug, PartialEq)]
struct Target {
    new_a: u32,
    new_b: u32,
}

// `gen` is a keyword since Rust 2024.
#[derive(Refield, Debug, PartialEq)]
struct Keywords {
    r#gen: u32,
    r#type: u32,
}

#[derive(Refield)]
struct More {
    new_a: u8,
    new_c: u8,
}

fn main() {
    let raw = Raw { old_a: 1, old_b: 2, r#gen: 3, r#type: 4 };
    let target = refield!(Target { for<X> new_X: raw.old_X as u32 });
    assert_eq!(target, Target { new_a: 1, new_b: 2 });
    let target = refield!(Target { #[cfg(all())] for<X> new_X: raw.old_X.into() });
    assert_eq!(target, Target { new_a: 1, new_b: 2 });
    let keywords = refield!(Keywords { for<X> X: raw.X.into() });
    assert_eq!(keywords, Keywords { r#gen: 3, r#type: 4 });
    #[cfg(no_source)]
    let _ = refield!(More { for<X> new_X: raw.old_X });
    #[cfg(overlap)]
    let _ = refield!(More { for<X> new_X: 1, for<X> X: 2 });
    #[cfg(no_fit)]
    let _ = refield!(More { #[cfg(all())] for<X> old_X: 1, new_a: missing });
    #[cfg(no_declared)]
    let _ = refield!(More { for<X> new_X: _ });
    println!("for_entries ok");
}
