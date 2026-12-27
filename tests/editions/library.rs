//! Structs that a crate of another edition constructs. `library2021` and `library2024`
//! are both this file.

use refield::Refield;

#[derive(Refield, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub text: &'a str,
    pub r#gen: u8,
    #[refield(default = 1 + 1)]
    pub n: u8,
}
