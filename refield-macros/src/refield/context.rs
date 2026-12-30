use proc_macro2::{Group, Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{Attribute, Error, ImplItem, ItemImpl, PathSegment, Result, Token, Type, parenthesized};

use super::call::Callee;
use super::common::{parse, qs};

/// A type of an `impl` block, such as `(Config, Model)` for `type Config = Model`, or
/// `(Self, Model)` for the type of the block.
pub struct Definition {
    pub attrs: Vec<Attribute>,
    /// The name, which can be `Self`. That is a keyword, so an `Ident` cannot be parsed from it.
    name: PathSegment,
    /// The type that the name stands for.
    Type: Type,
}

impl Parse for Definition {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let attrs = input.call(Attribute::parse_outer)?;
        let content;
        parenthesized!(content in input);
        let name = content.parse()?;
        content.parse::<Token![,]>()?;
        Ok(Self {
            attrs,
            name,
            Type: content.parse()?,
        })
    }
}

/// The attributes are not in the output.
impl ToTokens for Definition {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { name, Type, .. } = self;
        tokens.extend(quote! { (#name, #Type) });
    }
}

/// The input of `context!`: the types of an `impl` block with `#[refieldable]`, and a construction
/// in the block that names one of them.
pub struct Context {
    pub types: Vec<Definition>,
    /// The name of the type, which is `Self`, or `Assoc` for `Self::Assoc` and
    /// `<Self as Trait>::Assoc`.
    name: PathSegment,
    Requested: Group,
    Constructor: TokenStream,
    body: TokenTree,
}

impl Parse for Context {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input =>
            [types: Vec<Definition>],
            name: PathSegment,
            Requested: Group,
            (Constructor: TokenStream),
            body: TokenTree,
        )
    }
}

impl Context {
    /// Generates the macro of an `impl` block with `#[refieldable]`, which calls `context!` with
    /// the types of the block. It is defined next to the block, where only the code in the block
    /// can call it.
    pub fn define(item: &ItemImpl) -> TokenStream {
        let This = &item.self_ty;
        let types = item.items.iter().filter_map(|item| match item {
            ImplItem::Type(item) => {
                let (attrs, ident, Type) = (&item.attrs, &item.ident, &item.ty);
                Some(quote! { #(#attrs)* (#ident, #Type) })
            }
            _ => None,
        });
        qs! { Span::call_site() =>
            macro_rules! __refield_self_requires_a_refieldable_impl {
                ($($construction:tt)*) => {
                    $crate::context! { [(Self, #This), #(#types),*], $($construction)* }
                };
            }
        }
    }

    /// Returns the input without the types.
    pub fn construction(&self) -> TokenStream {
        let Self {
            name,
            Requested,
            Constructor,
            body,
            ..
        } = self;
        quote! { #name, #Requested, (#Constructor), #body }
    }

    /// Generates the call of the companion macro of the struct that the type stands for.
    pub fn expand(self) -> Result<TokenStream> {
        let Self {
            mut types,
            name,
            Requested,
            Constructor,
            body,
        } = self;
        let name = name.ident.unraw();
        // Follows definitions by other types of the block, such as `type Output = Self`. The types
        // are found by their names alone, so `type Config = <Self as Base>::Config`, which is a
        // type of another trait, leads back to itself. Each definition is used only once, so this
        // ends as well.
        let mut next = name.clone();
        while let Some(index) = types
            .iter()
            .position(|Definition { name, .. }| name.ident.unraw() == next)
        {
            match Callee::new(&types.swap_remove(index).Type) {
                Some(Callee::Context(other)) => next = other.unraw(),
                Some(Callee::Companion(path)) => {
                    // The struct literal is written with `Self` if the user has written it. But
                    // `<Self as Trait>::Assoc { ... }` is unstable (E0658), so for an associated
                    // type, the literal is written with the type that defines it.
                    let Constructor = if name == "Self" {
                        Constructor
                    } else {
                        path.to_token_stream()
                    };
                    let call = quote! { #Requested, (#Constructor), #body };
                    return Ok(Callee::Companion(path).call(&call));
                }
                None => break,
            }
        }
        Err(Error::new_spanned(
            &name,
            format!(
                "cannot find the struct that `{name}` stands for, because this `#[refieldable] \
                impl` block does not define `{next}` as a struct or a type alias; specify \
                `as Schema`"
            ),
        ))
    }
}
