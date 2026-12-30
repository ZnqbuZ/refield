use proc_macro2::{Group, Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{
    Attribute, Error, GenericArgument, ImplItem, ItemImpl, PathArguments, PathSegment, Result,
    Token, Type, TypePath, parenthesized, parse_quote,
};

use super::call::Callee;
use super::common::{parse, qs};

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
pub struct Context {
    pub types: Vec<Definition>,
    /// The name of the type, which is `Self`, or `Assoc` for `Self::Assoc` and
    /// `<Self as Trait>::Assoc`.
    name: PathSegment,
    Requested: Group,
    Schema: TypePath,
    body: TokenTree,
}

impl Parse for Context {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input =>
            [types: Vec<Definition>],
            name: PathSegment,
            Requested: Group,
            (Schema: TypePath),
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
            name,
            Requested,
            Schema,
            body,
            ..
        } = self;
        quote! { #name, #Requested, (#Schema), #body }
    }

    /// Generates the call of the companion macro of the struct that the type stands for.
    pub fn expand(self) -> Result<TokenStream> {
        let Self {
            mut types,
            name,
            Requested,
            mut Schema,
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
            let Definition { name, Type, .. } = types.swap_remove(index);
            // `<Self as Trait>::Assoc` cannot start a struct literal (E0658), and the alias
            // that lets it do so needs its generic arguments. A struct literal path can leave
            // them out, but this type cannot, so omitted arguments become `_`.
            if Schema.qself.is_some()
                && Schema
                    .path
                    .segments
                    .last()
                    .is_some_and(|last| last.arguments.is_none())
            {
                if let PathArguments::AngleBracketed(arguments) = &name.arguments {
                    if let Some(last) = Schema.path.segments.last_mut() {
                        let placeholders = arguments.args.iter().map(|argument| match argument {
                            GenericArgument::Lifetime(_) => quote!('_),
                            _ => quote!(_),
                        });
                        let ident = last.ident.clone();
                        *last = parse_quote!(#ident<#(#placeholders),*>);
                    }
                }
            }
            match Callee::new(&Type) {
                Some(Callee::Context(other)) => next = other.unraw(),
                Some(companion) => {
                    return Ok(companion.call(&quote! { #Requested, (#Schema), #body }));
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
