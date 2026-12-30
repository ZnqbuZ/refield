use proc_macro2::{Ident, TokenStream, TokenTree};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::token::Brace;
use syn::{Path, Result, Token, Type, TypePath};

use super::common::{bare, qs};

/// The input of `refield!`, such as `Alias as Schema { port: 80, ..raw }`.
pub struct CallInput {
    /// The type of the value that is constructed.
    pub Requested: TypePath,
    /// The type that says which struct this is. It is written after `as` if `Requested` is an
    /// alias or an associated type that has no schema.
    pub Schema: TypePath,
    /// The body, together with its braces.
    pub body: TokenTree,
}

impl Parse for CallInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let Requested = input.parse::<TypePath>()?;
        let Schema = if input.parse::<Option<Token![as]>>()?.is_some() {
            input.parse()?
        } else {
            Requested.clone()
        };
        if !input.peek(Brace) {
            return Err(input.error("expected `{` after type path"));
        }
        Ok(Self {
            Requested,
            Schema,
            body: input.parse()?,
        })
    }
}

/// The macro that `refield!` calls for a type.
pub enum Callee {
    /// The companion macro of a struct or of a type alias.
    Companion(Path),
    /// The macro of the annotated `impl` block around the construction. It finds the types of
    /// the block by their names: `Self`, or `Assoc` for `Self::Assoc` and
    /// `<Self as Trait>::Assoc`.
    ///
    /// `Trait` is not compared with the trait of the block, because it may be imported under
    /// another name. If it really is another trait, the macro may use the schema of the wrong
    /// struct. That is an error, because the requested type does not have the method that
    /// identifies this struct.
    Context(Ident),
}

impl Callee {
    /// Returns `None` if `Type` does not say which struct it is, such as `()` or
    /// `<T as Trait>::Assoc`.
    pub fn new(Type: &Type) -> Option<Self> {
        let TypePath { qself, path, .. } = bare(Type)?;
        let segments = path.segments.iter().collect::<Vec<_>>();
        match (&qself, &segments[..]) {
            (None, [this]) if this.ident == "Self" => Some(Self::Context(this.ident.clone())),
            (None, [this, assoc]) if this.ident == "Self" => {
                Some(Self::Context(assoc.ident.clone()))
            }
            // In front of the name of a struct are only modules. `Self` and generic arguments belong
            // to a type, so `Self::A::B` and `Model<u8>::Config` are associated types.
            (None, _) => segments
                .iter()
                .rev()
                .skip(1)
                .all(|module| module.ident != "Self" && module.arguments.is_none())
                .then(|| Self::Companion(path.clone())),
            (Some(qself), _) => match (Self::new(&qself.ty)?, &segments[qself.position..]) {
                (Self::Context(this), [assoc]) if this == "Self" => {
                    Some(Self::Context(assoc.ident.clone()))
                }
                _ => None,
            },
        }
    }

    /// Generates the call of this macro. `call` is the type of the value, the path of the struct
    /// literal, and the body.
    pub fn call(&self, call: &TokenStream) -> TokenStream {
        match self {
            Self::Companion(path) => quote! { #path! { @__refield_call #call } },
            // If there is no annotated block, the compiler reports that it cannot find the macro.
            // That is why the name of the macro says what is missing.
            Self::Context(name) => qs! { name.span() =>
                __refield_self_requires_a_refieldable_impl! { #name, #call }
            },
        }
    }
}
