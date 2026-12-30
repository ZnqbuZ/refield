use proc_macro2::{Ident, TokenStream, TokenTree};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::token::Brace;
use syn::{Path, Result, Token, Type, TypePath};

use super::common::{bare, is_associated, qs};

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
        let Type = match Type {
            Type::Path(Type) => Type,
            // A type that comes from a fragment of a `macro_rules!`, such as `$Type:ty`, is in a
            // group without visible delimiters.
            Type::Group(group) => return Self::new(&group.elem),
            Type::Paren(paren) => return Self::new(&paren.elem),
            _ => return None,
        };
        let path = &Type.path;
        let segments = path.segments.iter().collect::<Vec<_>>();
        match (&Type.qself, &segments[..]) {
            (None, [this]) if this.ident == "Self" => Some(Self::Context(this.ident.clone())),
            (None, [this, assoc]) if this.ident == "Self" => {
                Some(Self::Context(assoc.ident.clone()))
            }
            (None, _) => (!is_associated(path)).then(|| Self::Companion(bare(path))),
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
