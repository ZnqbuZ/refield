// A variable, a parameter, or a field that stands for a type is written like a type parameter,
// with a capital letter: `(#Type): ::core::marker::Sized`.
#![allow(non_snake_case)]

use proc_macro::TokenStream;
use syn::{Error, Result};

mod refield;

/// Returns the code that a macro generates, or its errors.
fn output(result: Result<proc_macro2::TokenStream>) -> TokenStream {
    result.unwrap_or_else(Error::into_compile_error).into()
}

#[proc_macro_attribute]
pub fn refieldable(args: TokenStream, input: TokenStream) -> TokenStream {
    refield::proc(args.into(), input.into()).into()
}

#[proc_macro_derive(Refield, attributes(refield))]
pub fn derive(input: TokenStream) -> TokenStream {
    output(refield::derive(input.into()))
}

#[proc_macro]
pub fn refield(input: TokenStream) -> TokenStream {
    output(refield::call(input.into()))
}

/// Finds the struct for `refield!(Self { ... })` or `refield!(Self::Assoc { ... })`. The macro of
/// the annotated `impl` block around the construction calls this with the types of the block.
#[doc(hidden)]
#[proc_macro]
pub fn context(input: TokenStream) -> TokenStream {
    output(refield::context(input.into()))
}

/// Generates the struct literal of a construction. The companion macro of a struct calls this
/// with the schema of the struct and the body that the user has written.
#[doc(hidden)]
#[proc_macro]
pub fn construct(input: TokenStream) -> TokenStream {
    output(refield::construct(input.into()))
}

/// Does the same as `construct!` for a construction whose fields have attributes, after the
/// compiler has applied these. See `Prepare`.
#[doc(hidden)]
#[proc_macro]
pub fn prepared(input: TokenStream) -> TokenStream {
    output(refield::prepared(input.into()))
}

/// Generates the companion macro of a type alias. It is called by the companion macro of the
/// aliased type, because only this macro knows the schema.
#[doc(hidden)]
#[proc_macro]
pub fn companion(input: TokenStream) -> TokenStream {
    output(refield::companion(input.into()))
}

/// Lets the compiler apply attributes such as `#[cfg(...)]` before a macro of this crate looks
/// at the code that contains them. A macro cannot do this itself, because it does not know
/// which features are enabled.
///
/// The compiler does this for the input of a derive. So `construct!` and `context!` output a
/// struct, which is called a carrier. It has a field for each written field of the construction, or
/// for each type of the annotated `impl` block, with the same attributes. The carrier itself has
/// two attributes:
///
/// - `#[derive(Prepare)]` receives the struct after the compiler has applied the attributes in
///   it. It defines a macro with the name of the struct. `name! { next ... }` calls the macro
///   `next!` of this crate with the fields that are left, and with `...`.
/// - `#[discard]` then deletes the struct.
#[doc(hidden)]
#[proc_macro_derive(Prepare)]
pub fn prepare(input: TokenStream) -> TokenStream {
    output(refield::prepare(input.into()))
}

/// Deletes the struct that it is on. See `Prepare`.
#[doc(hidden)]
#[proc_macro_attribute]
pub fn discard(_: TokenStream, _: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// The meaning of `#[refield(...)]` in an `impl` block with `#[refieldable]`, which is an error.
/// A struct that is defined in the block and has a derive is not affected, because the attribute
/// of the derive hides this one there.
#[doc(hidden)]
#[proc_macro_attribute]
pub fn misplaced(_: TokenStream, item: TokenStream) -> TokenStream {
    refield::misplaced(item.into()).into()
}
