//! Structs that are used by crates of the same and of the other edition. The crates
//! `library2021` and `library2024` both consist of this file.

use refield::Refield;

#[derive(Refield, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub text: &'a str,
    pub r#gen: u8,
    #[refield(default = 1 + 1)]
    pub n: u8,
}
