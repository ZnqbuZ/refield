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
- **No `Clone`, no allocation.** Automatic fields are moved by name. Nothing needs
  `Clone`, `Default`, or a conversion trait unless you ask for one.
- **Fallible conversions fit naturally.** Write `port: raw.port.parse()?` and let the rest
  of the fields flow across with `..raw`, including inside `TryFrom` implementations.
- **Conversions when you want them.** `name`, `with`, `default`, and `skip` describe
  per-field extraction, so the common wire-to-domain mapping is declarative.
- **Any struct shape.** Named, tuple, and unit structs, and mappings between them;
  generics, type aliases, `const fn`, and `no_std`.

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
| Rename the source | `#[refield(name = "raw_{}")]` | Reads `raw_port` for `port`; `{}` expands to the field name. On a struct, applies to every automatic field. |
| Convert values | `#[refield(with = value)]` | Apply a pseudo-closure helper to extracted values. |
| Heterogeneous conversion | `#[refield(with = \|s: &str\| title_case(s))]` | Names the input type in the pseudo-closure parameter when it differs from the target field type. Also works on the struct. |
| Generic conversion | `#[refield(with(<T> \|v: T\| where u64: From<T> { u64::from(v) }))]` | Accepts every source type the bounds allow. Generic parameters and `where` only fit in `with(...)`. Also works on the struct. |
| Per-field bounds | `#[refield(bound(T: Trait))]` | Adds `where` predicates to the generated helper, without constraining the struct. Parentheses syntax only. |
| `const` helpers | `#[refield(const)]`, `#[refieldable(const)]` | Generates `const fn` conversion/default helpers, so the call works in `const` contexts. |
| Default value | `#[refield(default = 60)]` | Initializes omitted fields without `..source`, or when marked `skip`. |
| Skip + default | `#[refield(skip, default = expr)]` | Never reads the source; initializes from the default. |
| Per-profile rules | `#[refield(on(fast), name = "fast_{}")]` | Declares a rule for a profile; `refield!(Config { @fast ..raw })` selects it. |
| Type aliases | `#[refieldable] type Alias = Target;` | Adds a companion macro under the alias's name. |
| `Self` in impls | `#[refieldable] impl Target { ... }` | Resolves `refield!(Self { ... })` to the impl's type. |
| Associated types | `refield!(<T as Trait>::Assoc as Schema { ..raw })` | Names the schema explicitly; an annotated `impl` resolves `Self::Assoc` for you, and the schema identity check rejects the wrong type. |
| Custom `Deref` wrappers | `refield!(Target { &wrapper as &Raw.., a: 1 })` | Pins the final reference so each `Deref` layer runs once; `&make_wrapper() as &Raw..` also extends the temporary's lifetime. |
| Crate redirect | `#[refield(crate = patches)]` | For renamed or re-exported `refield`. |

## Examples

### `TryFrom` with a fallible field

```rust
use core::num::ParseIntError;
use refield::{Refield, refield};

struct Raw {
    port: Option<&'static str>,
    host: &'static str,
}

#[derive(Refield, Debug, PartialEq)]
struct Config {
    port: u16,
    #[refield(with = |host: &'static str| host.into())]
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
    let config = Config::try_from(Raw { port: Some("8080"), host: "localhost" }).unwrap();
    assert_eq!(config, Config { port: 8080, host: "localhost".into() });
}
```

`raw.port` is consumed before `..raw` moves `raw.host`, so the fallible conversion and
the automatic spread coexist. Neither type needs `Clone`.

### One rule for the whole struct

`name` and `with` can be declared once on the struct. A field-level attribute overrides them
for that field:

```rust
use refield::{Refield, refield};

struct Raw { raw_port: u16, raw_retries: u16, legacy_name: String }

#[derive(Refield, Debug, PartialEq)]
#[refield(name = "raw_{}", with = |value: u16| u32::from(value))]
struct Config {
    port: u32,
    retries: u32,
    // Reads `legacy_name` instead of `raw_name`, and moves it unchanged.
    #[refield(name = "legacy_name", with = |name| name)]
    name: String,
}

fn main() {
    let raw = Raw { raw_port: 8080, raw_retries: 3, legacy_name: "node".into() };
    assert_eq!(
        refield!(Config { ..raw }),
        Config { port: 8080, retries: 3, name: "node".into() },
    );
}
```

### Multiple raw layouts with profiles

One target struct can be built from several raw layouts. Fields declare an extra rule per
**profile** with `on(...)`, and the call selects one with `@name` as the first entry of the body.
Fields without a rule for that profile use their default rule.

```rust
use refield::{Refield, refield};

struct Raw {
    host: String,
    fast_host: String,
    port: u16,
    label: &'static str,
}

#[derive(Refield, Debug, PartialEq)]
struct Config {
    #[refield(on(fast), name = "fast_host")]
    host: String,
    #[refield(on(fast), with = |port: u16| port / 2)]
    #[refield(on(thorough), with = |port: u16| port * 2)]
    port: u16,
    // No `on`: this attribute contributes to the default rule.
    #[refield(with = |label: &'static str| label.to_string())]
    #[refield(on(fast, thorough), with = |label: &str| label.to_uppercase())]
    label: String,
    #[refield(skip, default = 1)]
    version: u8,
}

fn main() {
    let raw = || Raw {
        host: "default.example".into(),
        fast_host: "fast.example".into(),
        port: 100,
        label: "node",
    };

    let plain = refield!(Config { ..raw() });
    assert_eq!(plain.host, "default.example");
    assert_eq!(plain.port, 100);
    assert_eq!(plain.label, "node");

    let fast = Config! { @fast ..raw() };
    assert_eq!(fast.host, "fast.example");
    assert_eq!(fast.port, 50);
    assert_eq!(fast.label, "NODE");
}
```

## Learn more

The API documentation covers each topic in depth:

- [Field and struct attributes](https://docs.rs/refield/latest/refield/#field-and-struct-attributes),
  including conversions, defaults, `const` helpers, and
  [profiles](https://docs.rs/refield/latest/refield/#profiles-per-call-source-rules)
- [Evaluation order and temporaries](https://docs.rs/refield/latest/refield/#evaluation-order-and-temporaries),
  including value sources, `Deref` wrappers, and nested calls
- [Generics, aliases, and `Self`](https://docs.rs/refield/latest/refield/#generics-aliases-and-self)
  and [associated types](https://docs.rs/refield/latest/refield/#associated-types)
- [Visibility, exports, and crate paths](https://docs.rs/refield/latest/refield/#visibility-exports-and-crate-paths)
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
