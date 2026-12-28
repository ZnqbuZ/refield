//! The edition of the user's crate decides when a temporary at the end of a block or in an
//! `if let` is dropped. The macros must not change this, so everything is dropped as in a
//! struct literal. Rust 2021 and Rust 2024 differ here.
use refield::{Refield, refield, refieldable};
use std::cell::RefCell;

thread_local! {
    static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn note(event: &'static str) -> u8 {
    LOG.with(|log| log.borrow_mut().push(event));
    1
}

struct Noted;

impl Noted {
    fn nothing(&self) -> Option<u8> {
        None
    }
}

impl Drop for Noted {
    fn drop(&mut self) {
        note("drop");
    }
}

/// Returns the events that are noted while `$construction` is evaluated.
macro_rules! log {
    ($construction:expr) => {{
        let _ = $construction;
        LOG.with(RefCell::take)
    }};
}

/// Checks that `$value` behaves in the same way in every place where a user can write it, and
/// returns the events.
macro_rules! check {
    ($($value:tt)*) => {{
        #[derive(Refield)]
        #[allow(dead_code)]
        struct Target {
            #[refield(default = $($value)*)]
            a: u8,
            b: u8,
        }

        #[refieldable]
        impl Target {
            fn new() -> Self {
                refield!(Self { #[cfg(all())] a: $($value)*, b: note("next") })
            }
        }

        #[allow(unused_braces)]
        fn function() -> u8 {
            $($value)*
        }

        let native = log!(Target { a: $($value)*, b: note("next") });
        assert_eq!(log!(refield!(Target { a: $($value)*, b: note("next") })), native);
        assert_eq!(log!(refield!(Target { #[cfg(all())] a: $($value)*, b: note("next") })), native);
        assert_eq!(log!(refield!(Target { #[cfg(all())] for<X> X: $($value)*, b: note("next") })), native);
        assert_eq!(log!(Target::new()), native);
        // A default is the body of a method, so it behaves like the body of a function.
        assert_eq!(log!(refield!(Target { a: _, b: 1 })), log!(function()));
        native
    }};
}

fn main() {
    let block = check!({ Noted.nothing().unwrap_or(1) });
    let if_let = check!(if let Some(a) = Noted.nothing() { a } else { note("else") });
    println!("user_blocks ok: {block:?}, {if_let:?}");
}
