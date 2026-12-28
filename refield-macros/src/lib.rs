// A variable, a parameter, or a field that stands for a type is written like a type parameter,
// with a capital letter: `(#Type): ::core::marker::Sized`.
#![allow(non_snake_case)]

use proc_macro::TokenStream;

mod refield;

#[proc_macro_attribute]
pub fn refieldable(args: TokenStream, input: TokenStream) -> TokenStream {
    refield::proc(args.into(), input.into()).into()
}

#[proc_macro_derive(Refield, attributes(refield))]
pub fn derive(input: TokenStream) -> TokenStream {
    refield::derive(input.into())
        .unwrap_or_else(|error| error.to_compile_error())
        .into()
}

#[proc_macro]
pub fn refield(input: TokenStream) -> TokenStream {
    refield::call(input.into())
        .unwrap_or_else(|error| error.to_compile_error())
        .into()
}

/// Generates the struct literal of a construction. The companion macro of a struct calls this
/// with the schema of the struct and the body that the user has written.
#[doc(hidden)]
#[proc_macro]
pub fn construct(input: TokenStream) -> TokenStream {
    refield::construct(input.into())
        .unwrap_or_else(|error| error.to_compile_error())
        .into()
}

/// Does the same as `construct!` for a construction whose fields have attributes, after the
/// compiler has applied these. See `Prepare`.
#[doc(hidden)]
#[proc_macro]
pub fn prepared(input: TokenStream) -> TokenStream {
    refield::prepared(input.into())
        .unwrap_or_else(|error| error.to_compile_error())
        .into()
}

/// Generates the companion macro of a type alias. It is called by the companion macro of the
/// aliased type, because only this macro knows the schema.
#[doc(hidden)]
#[proc_macro]
pub fn companion(input: TokenStream) -> TokenStream {
    refield::companion(input.into())
        .unwrap_or_else(|error| error.to_compile_error())
        .into()
}

/// Lets the compiler apply attributes such as `#[cfg(...)]` before a macro of this crate looks
/// at the code that contains them. A macro cannot do this itself, because it does not know
/// which features are enabled.
///
/// The compiler does this for the input of a derive. So `#[refieldable]` on an `impl` block,
/// and `construct!` for a field with attributes, output a struct that contains the code, which
/// is called a carrier. It has two attributes:
///
/// - `#[derive(Prepare)]` receives the struct after the compiler has applied the attributes in
///   it, and generates what is really needed, such as the `impl` block.
/// - `#[discard]` then deletes the struct.
#[doc(hidden)]
#[proc_macro_derive(Prepare)]
pub fn prepare(input: TokenStream) -> TokenStream {
    refield::prepare(input.into())
        .unwrap_or_else(|error| error.to_compile_error())
        .into()
}

/// Deletes the struct that it is on. See `Prepare`.
#[doc(hidden)]
#[proc_macro_attribute]
pub fn discard(_: TokenStream, _: TokenStream) -> TokenStream {
    TokenStream::new()
}
