//! What crates of the same and of the other edition use. The crates `library2021` and
//! `library2024` both consist of this file.

use refield::Refield;

#[derive(Refield, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub text: &'a str,
    pub r#gen: u8,
    #[refield(default = 1 + 1)]
    pub n: u8,
}

/// Constructs a `$Target` from the field `$part` of `$whole`.
#[macro_export]
macro_rules! from_part {
    ($Target:ident, $whole:ident.$part:tt) => {
        refield!($Target { ..::core::convert::identity($whole).$part })
    };
}
