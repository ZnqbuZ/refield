use proc_macro2::TokenStream;
use quote::quote_spanned;
use syn::parse::{Parse, ParseStream};
use syn::token::Brace;
use syn::{Path, Result, Token, TypePath, braced};

/// The input of `refield!`, such as `Alias as Schema { port: 80, ..raw }`.
pub struct CallInput {
    /// The type of the value that is constructed.
    pub Requested: TypePath,
    /// The path after `as`. It names the schema if `Requested` is an alias or an associated
    /// type that has none.
    pub r#as: Option<Path>,
    /// The body, together with its braces.
    pub body: TokenStream,
}

impl Parse for CallInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let Requested = input.parse()?;
        let r#as = if input.peek(Token![as]) {
            input.parse::<Token![as]>()?;
            Some(input.parse()?)
        } else {
            None
        };
        if !input.peek(Brace) {
            return Err(input.error("expected `{` after type path"));
        }
        let content;
        let span = braced!(content in input).span.join();
        let body = content.parse::<TokenStream>()?;
        if !input.is_empty() {
            return Err(input.error("unexpected tokens after struct initialization body"));
        }
        Ok(Self {
            Requested,
            r#as,
            body: quote_spanned! { span => { #body } },
        })
    }
}
