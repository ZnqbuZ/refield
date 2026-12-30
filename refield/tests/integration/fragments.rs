//! Types, bodies, and expressions from the fragments of a `macro_rules!`.

use super::*;

mod body_fragments {
    use super::*;

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Target {
        value: u8,
    }

    struct Raw {
        value: u8,
    }

    #[refieldable]
    impl Target {
        fn build(raw: Raw) -> Self {
            as_block!(Self { ..raw })
        }
    }

    // The compiler puts a fragment such as `$body:block` into a group without visible
    // delimiters.
    macro_rules! as_block {
        ($Target:ident $body:block) => {
            refield!($Target $body)
        };
    }
    use as_block;

    macro_rules! as_expr {
        ($Target:ident $body:expr) => {
            refield!($Target $body)
        };
    }

    macro_rules! as_token {
        ($Target:ident $body:tt) => {
            refield!($Target $body)
        };
    }

    #[test]
    fn the_body_can_be_any_fragment() {
        let raw = Raw { value: 1 };
        assert_eq!(as_block!(Target { raw.. }), Target { value: 1 });
        assert_eq!(as_expr!(Target { ..raw }), Target { value: 1 });
        assert_eq!(as_token!(Target { value: 2, ..raw }), Target { value: 2 });
        assert_eq!(Target::build(raw), Target { value: 1 });
    }
}

mod type_fragments {
    use super::*;

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Target<T> {
        value: T,
    }

    struct Raw {
        value: u8,
    }

    trait Build {
        type Output;

        fn build(self) -> Self::Output;
    }

    macro_rules! build {
        ($Type:ty, $raw:expr) => {
            refield!(<$Type as Build>::Output { ..$raw })
        };
    }

    macro_rules! annotate {
        ($Type:ty) => {
            #[refieldable]
            type Alias = $Type;

            #[refieldable]
            impl $Type {
                fn new(raw: Raw) -> Self {
                    refield!(Self { ..raw })
                }
            }

            #[refieldable]
            impl Build for Raw {
                type Output = $Type;

                fn build(self) -> Self::Output {
                    build!(Self, self)
                }
            }

            fn construct(raw: Raw) -> $Type {
                refield!($Type { ..raw })
            }
        };
    }
    annotate!(Target<u8>);

    #[test]
    fn a_type_can_be_a_fragment_wherever_it_is_named() {
        let target = Target { value: 1 };
        let raw = || Raw { value: 1 };
        assert_eq!(refield!(Alias { ..raw() }), target);
        assert_eq!(Target::new(raw()), target);
        assert_eq!(raw().build(), target);
        assert_eq!(construct(raw()), target);
    }
}

/// Parentheses around a type mean nothing in Rust, except for a warning. So a macro can put them
/// around a type that it receives as tokens.
#[allow(unused_parens)]
mod types_in_parentheses {
    use super::*;

    struct Raw {
        a: u8,
    }

    #[derive(Refield, Debug, PartialEq)]
    struct Target<T> {
        a: T,
    }

    trait Build {
        type Output;
        fn build(self) -> Self::Output;
    }

    macro_rules! define {
        ($Alias:ident = $($Type:tt)+) => {
            #[refieldable]
            type $Alias = ($($Type)+);

            #[refieldable]
            impl ($($Type)+) {
                fn new(raw: Raw) -> Self {
                    refield!(Self { ..raw })
                }
            }

            #[refieldable]
            impl Build for Raw {
                type Output = ($($Type)+);

                fn build(self) -> Self::Output {
                    refield!(<(Self) as Build>::Output { ..self })
                }
            }
        };
    }

    define!(Alias = Target<u8>);

    #[test]
    fn a_type_can_be_in_parentheses_wherever_it_is_named() {
        let target = Target { a: 1 };
        assert_eq!(refield!(Alias { ..Raw { a: 1 } }), target);
        assert_eq!(Target::<u8>::new(Raw { a: 1 }), target);
        assert_eq!(Raw { a: 1 }.build(), target);
    }
}

/// Defaults that start with a block. They are the body of a method, where a `match` at the
/// beginning would be a statement of its own. So the generated code needs parentheses.
mod expressions_that_start_with_a_block {
    use super::*;

    #[derive(Refield, Debug, PartialEq)]
    struct Target {
        #[refield(default = match 0 { 0 => 1, _ => 2 } + 1)]
        matched: u8,
        #[refield(default = if cfg!(all()) { 1 } else { 2 } + 1)]
        chosen: u8,
    }

    #[test]
    fn they_are_read_to_their_end() {
        let (matched, chosen) = (2, 2);
        assert_eq!(refield!(Target {}), Target { matched, chosen });
    }
}

/// Values and sources from a fragment such as `$value:expr`. The compiler puts them into a
/// group without visible delimiters.
mod expressions_from_fragments {
    use refield::{Refield, refield};

    struct Raw {
        name: String,
        count: u8,
        rest: String,
    }

    fn raw() -> Raw {
        Raw {
            name: "name".into(),
            count: 1,
            rest: "rest".into(),
        }
    }

    #[derive(Refield, Debug, PartialEq, Eq)]
    struct Target {
        name: String,
        count: u8,
    }

    macro_rules! counted {
        ($raw:expr) => {
            Target! { count: 2, ..$raw }
        };
    }

    #[test]
    fn a_name_is_read_in_place() {
        struct Holder {
            raw: Raw,
        }
        let expected = |count| Target {
            name: "name".into(),
            count,
        };
        let holder = Holder { raw: raw() };
        assert_eq!(counted!(holder.raw), expected(2));
        assert_eq!((holder.raw.count, &*holder.raw.rest), (1, "rest"));
        let boxed = Box::new(raw());
        assert_eq!(counted!(boxed), expected(2));
        assert_eq!(boxed.rest, "rest");
    }

    macro_rules! defaulted {
        ($default:expr) => {
            #[derive(Refield)]
            struct Defaulted {
                #[refield(default = $default)]
                count: u8,
            }
        };
    }

    defaulted!(3 + 4);

    macro_rules! defaulted_by_a_block {
        ($default:block) => {
            // The braces belong to the fragment, so the user could not remove them.
            #[deny(unused_braces)]
            #[derive(Refield)]
            struct DefaultedByABlock {
                #[refield(default = $default)]
                count: u8,
            }
        };
    }

    defaulted_by_a_block!({ 3 + 4 });

    #[test]
    fn a_default_can_be_a_fragment() {
        assert_eq!(refield!(Defaulted { ..raw() }).count, 1);
        assert_eq!(refield!(Defaulted {}).count, 7);
        assert_eq!(refield!(DefaultedByABlock {}).count, 7);
    }
}
