//! The edition of the crate that defines a struct changes nothing where it is
//! constructed: neither how long temporaries live, nor which names are read.

use refield::refield;

#[derive(Clone, Copy)]
struct Raw {
    r#gen: u8,
}

fn raw() -> Raw {
    Raw { r#gen: 7 }
}

macro_rules! check {
    ($library:ident) => {{
        use $library::View;

        let front = refield!(View { raw().., text: &String::from("front"), n: _ });
        let place = raw();
        let back = refield!(View { text: &String::from("back"), n: _, ..place });
        let attributed = refield!(View {
            raw()..,
            #[cfg(any())]
            text: missing_name,
            #[cfg(all())]
            text: &String::from("attributed"),
            n: _,
        });
        let direct = View! { text: &String::from("direct"), r#gen: 7, n: _ };
        for (view, text) in [
            (front, "front"),
            (back, "back"),
            (attributed, "attributed"),
            (direct, "direct"),
        ] {
            assert_eq!(view, View { text, r#gen: 7, n: 2 });
        }

        // Consumed in the same statement.
        let consume = |view: View<'_>| view.text.len();
        assert_eq!(consume(refield!(View { raw().., text: &String::from("x"), n: _ })), 1);
        assert_eq!(
            consume(refield!(View { raw().., #[cfg(all())] text: &String::from("xy"), n: _ })),
            2
        );
    }};
}

fn main() {
    check!(library2021);
    check!(library2024);
    println!("other_edition ok");
}
