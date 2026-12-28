//! A field with the name `gen`, which is a keyword since Rust 2024. It is read by its name,
//! like any other field.

use refield::{Refield, refield};

#[derive(Clone, Copy)]
struct Raw {
    r#gen: u8,
}

#[derive(Refield)]
struct Kept {
    r#gen: u8,
}

fn main() {
    let raw = Raw { r#gen: 1 };
    assert_eq!(refield!(Kept { ..raw }).r#gen, 1);
    assert_eq!(refield!(Kept { r#gen: 2, ..raw }).r#gen, 2);
    println!("keyword_names ok");
}
