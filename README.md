# refield

**Cross-type struct update syntax for Rust: spread fields from any source type.**

[![crates.io](https://img.shields.io/crates/v/refield.svg)](https://crates.io/crates/refield)
[![Documentation](https://docs.rs/refield/badge.svg)](https://docs.rs/refield)
[![CI](https://github.com/ZnqbuZ/refield/actions/workflows/rust.yml/badge.svg)](https://github.com/ZnqbuZ/refield/actions/workflows/rust.yml)
[![no_std](https://img.shields.io/badge/no__std-compatible-blue.svg)](#why-refield)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

Add `#[derive(Refield)]` to a target struct and construct it with
`refield!(Target { port: raw_port, ..raw })`, where `raw` is a value of a **different**
type. Explicit fields are written as usual; every other field is taken from `raw` by
name, moving it out without `Clone`.

Use it for `TryFrom<Raw>` conversions, mapping protobuf or wire types to domain types,
and any "build this type from that type" code that would otherwise be a wall of
`field: raw.field` lines.

This page is an overview. The [API documentation](https://docs.rs/refield) is the complete
reference and has an example for every feature.

## Why refield?

- **Cross-type spread.** Native `..raw` update syntax requires both sides to be the same
  type. `refield!` lifts that: the source can be any struct with matching field names.
- **Partial moves stay available.** Explicit fields are evaluated *before* `..raw` is
  consumed, so they can move, borrow, or parse individual source fields. The remaining
  fields are still moved automatically.
- **No `Clone`, no allocation.** Automatic fields are moved by name. Nothing needs `Clone`
  or a conversion trait, and only a `default` that you ask for needs `Default`.
- **Fallible conversions fit naturally.** Write `port: raw.port.parse()?` and let the rest
  of the fields flow across with `..raw`, including inside `TryFrom` implementations.
- **The target describes only itself.** `ref` and `default` say how it holds a field and what
  the field is without a source. Where a source differs, the construction says so.
- **Any struct shape.** Named, tuple, and unit structs; generics, type aliases, `const fn`, and `no_std`.

It is a lightweight layer over a struct literal: the macro expands to field accesses and
`let` bindings, so it also works in `const` contexts.

## Quick start

Works on stable Rust 1.88 and later, from both edition 2021 and edition 2024 crates.

```sh
cargo add refield
```

```rust
use refield::{Refield, refield};

struct Raw {
    host: &'static str,
    port: u16,
}

#[derive(Refield, Debug, PartialEq)]
struct Config {
    host: String,
    port: u16,
}

fn main() {
    let raw = Raw { host: "localhost", port: 8080 };

    // `host` is converted explicitly; `port` is moved from `raw` by name.
    let config = refield!(Config {
        host: raw.host.to_owned(),
        ..raw
    });

    assert_eq!(config, Config { host: "localhost".into(), port: 8080 });
}
```

The derive also generates a companion macro, so `Config! { ..raw }` works when `Config`
is in scope under its original name.

## What you can do

| Feature | Example | Behavior |
| --- | --- | --- |
| Cross-type update | `refield!(Config { ..raw })` | Automatic fields are moved from `raw` by name. |
| Companion macro | `Config! { ..raw }` | Same body, resolved through the struct's own path. |
| Explicit overrides | `refield!(Config { port: parse(raw.port)?, ..raw })` | Written fields bypass all automatic rules. |
| Source written first | `refield!(Config { make_raw()?.., port: 1 })` | Reads the source before the written fields; any expression may come first. |
| Renamed and nested fields | `refield!(Config { cert: raw.tls.cert, ..raw })` | Moves only that field, so the rest of `raw.tls` stays usable. |
| Many fields at once | `refield!(Config { for<X> new_X: raw.old_X.into(), ..raw })` | Writes every field that fits `new_X`, such as `new_port: raw.old_port.into()`. |
| Read by reference | `#[refield(ref)]` | Stores `&raw.field`, for a view that copies nothing. Also works on the struct, where a field with `ref = false` is still moved. |
| Default value | `#[refield(default = 60)]` | Initializes omitted fields without `..source`. |
| `const` default | `#[refield(default = const { 60 })]` | Can be used in `const` contexts. |
| Default with bounds | `#[refield(default(where T: Default \|\| T::default()))]` | Only the helper requires the bound, not the struct. |
| Default on demand | `refield!(Config { ttl: _, ..raw })` | Takes the declared default where the source does not have the field. |
| Type aliases | `#[refieldable] type Alias = Target;` | Adds a companion macro under the alias's name. |
| `Self` in impls | `#[refieldable] impl Target { ... }` | Resolves `refield!(Self { ... })` to the impl's type. |
| Associated types | `refield!(<T as Trait>::Assoc as Schema { ..raw })` | Names the schema explicitly; an annotated `impl` resolves `Self::Assoc` for you, and the schema identity check rejects the wrong type. |
| Sources that run code | `refield!(Target { &raws[i].., a: 1 })` | A name such as `raw` or `self.raw` is read field by field, so the other fields stay usable. Anything else, such as `make_raw()`, `&raws[i]`, or `&*wrapper`, is evaluated once, and written first if fields are written. |
| Re-exports | `pub use refield;` | The macros work under any path, also in a crate that does not depend on `refield`. |

## Examples

### `TryFrom` with a fallible field

```rust
use core::num::ParseIntError;
use refield::{Refield, refield};

struct Raw {
    port: Option<&'static str>,
    host: String,
}

#[derive(Refield, Debug, PartialEq)]
struct Config {
    port: u16,
    host: String,
}

impl TryFrom<Raw> for Config {
    type Error = ParseIntError;

    fn try_from(raw: Raw) -> Result<Self, Self::Error> {
        Ok(refield!(Config {
            port: raw.port.unwrap_or("0").parse()?,
            ..raw
        }))
    }
}

fn main() {
    let config = Config::try_from(Raw { port: Some("8080"), host: "localhost".into() }).unwrap();
    assert_eq!(config, Config { port: 8080, host: "localhost".into() });
}
```

`raw.port` is consumed before `..raw` moves `raw.host`, so the fallible conversion and
the automatic spread coexist. Neither type needs `Clone`.

### A view that copies nothing

`ref` stores `&raw.field`. On the struct it applies to every field that does not say otherwise:

```rust
use refield::{Refield, refield};

struct Raw { host: String, tags: Vec<String>, port: u16 }

#[derive(Refield, Debug, PartialEq)]
#[refield(ref)]
struct View<'a> {
    host: &'a str,
    tags: &'a [String],
    #[refield(ref = false)]
    port: u16,
}

fn main() {
    let raw = Raw { host: "localhost".into(), tags: vec!["a".into()], port: 80 };
    let view = refield!(View { ..raw });
    assert_eq!(view, View { host: &raw.host, tags: &raw.tags, port: 80 });
}
```

## Learn more

The API documentation covers each topic in depth:

- [Field and struct attributes](https://docs.rs/refield/latest/refield/#field-and-struct-attributes),
  including views and defaults
- [Evaluation order and temporaries](https://docs.rs/refield/latest/refield/#evaluation-order-and-temporaries),
  including value sources, `Deref` wrappers, and nested calls
- [Generics, aliases, and `Self`](https://docs.rs/refield/latest/refield/#generics-aliases-and-self)
  and [associated types](https://docs.rs/refield/latest/refield/#associated-types)
- [Visibility and exports](https://docs.rs/refield/latest/refield/#visibility-and-exports)
- [Limitations](https://docs.rs/refield/latest/refield/#limitations)

## Development

Use the `refield` crate in your application; it re-exports the macros from
`refield-macros`.

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
# The same cases as Rust 2021 and Rust 2024 callers, with their diagnostics:
cargo fetch --manifest-path tests/editions/Cargo.toml && tests/editions/run.sh
```

Bug reports and usage examples are welcome in
[GitHub issues](https://github.com/ZnqbuZ/refield/issues). Please include a small
reproduction and your Rust version when reporting a problem.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.
