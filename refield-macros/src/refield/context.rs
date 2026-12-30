use proc_macro2::TokenTree;
use syn::parse::{Parse, ParseStream};
use syn::{Attribute, PathSegment, Result, Token, Type, parenthesized};

use super::call::Paths;
use super::common::parse;

/// A type of an `impl` block, such as `(View<'a>, Model<'a>)` for `type View<'a> = Model<'a>`, or
/// `(Self, Model)` for the type of the block.
pub struct Definition {
    pub attrs: Vec<Attribute>,
    /// The name with its generic parameters. It can also be `Self`, which is a keyword, so an
    /// `Ident` cannot be parsed from it.
    pub name: PathSegment,
    /// The type that the name stands for.
    pub Type: Type,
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

/// The input of `context!`: the types of an `impl` block with `#[refieldable]`, and a construction
/// in the block that names one of them.
pub struct ContextInput {
    pub types: Vec<Definition>,
    /// The name of the type, which is `Self`, or `Assoc` for `Self::Assoc` and
    /// `<Self as Trait>::Assoc`.
    pub name: PathSegment,
    pub paths: Paths,
    pub body: TokenTree,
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
