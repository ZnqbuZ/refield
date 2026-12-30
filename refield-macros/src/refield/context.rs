use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{
    Attribute, Error, ImplItem, ItemImpl, PathSegment, Result, Token, Type, TypePath, parenthesized,
};

use super::call::{Callee, Paths};
use super::common::{bare, parse, qs};
use super::construct::around;

/// A type of an `impl` block, such as `(View<'a>, Model<'a>)` for `type View<'a> = Model<'a>`, or
/// `(Self, Model)` for the type of the block.
pub struct Definition {
    pub attrs: Vec<Attribute>,
    /// The name with its generic parameters. It can also be `Self`, which is a keyword, so an
    /// `Ident` cannot be parsed from it.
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
pub struct ContextInput {
    pub types: Vec<Definition>,
    /// The name of the type, which is `Self`, or `Assoc` for `Self::Assoc` and
    /// `<Self as Trait>::Assoc`.
    name: PathSegment,
    paths: Paths,
    body: TokenTree,
}

impl Parse for ContextInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input =>
            [types: Vec<Definition>],
            name: PathSegment,
            paths: Paths,
            body: TokenTree,
        )
    }
}

impl ContextInput {
    /// Generates the macro of an `impl` block with `#[refieldable]`, which calls `context!` with
    /// the types of the block. It is defined next to the block, where only the code in the block
    /// can call it.
    pub fn define(item: &ItemImpl) -> TokenStream {
        let This = &item.self_ty;
        let types = item.items.iter().filter_map(|item| match item {
            ImplItem::Type(item) => {
                let (attrs, ident, Type) = (&item.attrs, &item.ident, &item.ty);
                let (_, parameters, _) = item.generics.split_for_impl();
                Some(quote! { #(#attrs)* (#ident #parameters, #Type) })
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
            name, paths, body, ..
        } = self;
        quote! { #name, #paths, #body }
    }

    /// Generates the call of the companion macro of the struct that the type stands for.
    pub fn expand(self) -> Result<TokenStream> {
        let Self {
            mut types,
            name,
            mut paths,
            body,
        } = self;
        let name = name.ident.unraw();
        // Follows definitions by other types of the block, such as `type Output = Self`. The types
        // are found by their names alone, so `type Config = <Self as Base>::Config`, which is a
        // type of another trait, leads back to itself. Each definition is used only once, so this
        // ends as well.
        let mut next = name.clone();
        let mut Constructor = None::<TypePath>;
        let mut incomplete = true;
        while let Some(index) = types
            .iter()
            .position(|Definition { name, .. }| name.ident.unraw() == next)
        {
            let Definition { name, Type, .. } = types.swap_remove(index);
            // The struct literal has the last path. It only contains `<Self as Trait>::Assoc` as a
            // type, which is not complete without its generic arguments. As long as they are left
            // out, the path of the definition is `Constructor`, the new last path, and the compiler
            // infers them. The macro cannot write a `_` for each of them instead, because it does
            // not know how many there are: `Assoc` can also be the type of another trait.
            incomplete &= !name.arguments.is_none()
                && matches!(
                    Constructor.as_ref().or(paths.list.last()),
                    Some(TypePath { qself: Some(_), path, .. })
                        if path.segments.last().is_some_and(|last| last.arguments.is_none())
                );
            if incomplete {
                Constructor = bare(&Type);
            }
            match Callee::new(&Type) {
                Some(Callee::Context(other)) => next = other.unraw(),
                Some(companion) => {
                    if let Some(Constructor) = Constructor {
                        let (start, end) = around(paths.list.last());
                        paths.add(Constructor, start, end)?;
                    }
                    return Ok(companion.call(&paths, &body));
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
