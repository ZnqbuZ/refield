//! `#[refield(...)]` configures a struct or an alias. At every other place in an `impl` block with
//! `#[refieldable]`, it is an error, and causes no other errors. With `--cfg misplaced`, it is at
//! all these places.
use refield::{Refield, refield, refieldable};

#[derive(Refield)]
struct Model<T> {
    a: T,
}

struct Raw {
    a: u8,
}

trait Build<T> {
    const ZERO: u8;
    type Out;

    fn build(self, b: u8) -> Self::Out;
}

macro_rules! method {
    ($(#[$attr:meta])* $name:ident) => {
        $(#[$attr])*
        fn $name() {}
    };
}

#[refieldable]
#[cfg_attr(misplaced, refield(ref))]
impl<#[cfg_attr(misplaced, refield(ref))] T> Build<T> for Raw {
    #[cfg_attr(misplaced, refield(default))]
    const ZERO: u8 = 0;

    #[cfg_attr(misplaced, cfg_attr(all(), refield(as = Model)))]
    type Out = Model<u8>;

    #[cfg_attr(misplaced, refield(ref))]
    fn build(self, #[cfg_attr(misplaced, refield(default))] b: u8) -> Self::Out {
        // A struct or an alias in a method can have the attribute.
        #[derive(Refield)]
        #[refield(ref)]
        struct Derived<'a> {
            a: &'a u8,
            #[refield(ref = false, default = 1)]
            b: u8,
        }

        #[refieldable]
        #[refield(as = Derived)]
        type Alias<'a> = Derived<'a>;

        let derived = refield!(Alias { b, ..self });
        let a = *derived.a + derived.b + refield!(Derived { a: &b, b: _ }).b;
        refield!(Self::Out { a })
    }
}

#[refieldable]
impl Raw {
    #[cfg_attr(misplaced, refield(default))]
    method!(created);
    #[cfg(misplaced)]
    method!(#[refield(default)] another);
}

fn main() {
    Raw::created();
    let model = Build::<()>::build(Raw { a: 1 }, <Raw as Build<()>>::ZERO + 2);
    assert_eq!(model.a, 4);
    println!("misplaced attributes ok");
}
