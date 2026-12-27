use darling::util::{Override, SpannedValue};
use darling::{FromAttributes, FromMeta};
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident};
use syn::parse::{Parse, ParseStream};
use syn::{Expr, ExprLit, Lit, Meta, Path, Result, WhereClause, parse_quote, parse2};

#[derive(Debug, FromMeta)]
#[darling(default)]
pub(super) struct Crate(Path);

impl Crate {
    /// The runtime path resolved from the *current* compilation's manifest.
    ///
    /// `None` means this crate has no usable `refield` dependency entry, so a
    /// caller that needs to tell a real call-site entry from the definition-site
    /// default can fall back to `Default::default` explicitly.
    pub(super) fn infer() -> Option<Self> {
        match crate_name("refield") {
            Ok(FoundCrate::Name(name)) => {
                let name = format_ident!("{}", name);
                Some(Self(parse_quote! { ::#name }))
            }
            // Inside the runtime crate itself (including its doctests), the
            // `extern crate self as refield` alias makes `::refield` valid.
            Ok(FoundCrate::Itself) => Some(Self::default()),
            Err(_) => None,
        }
    }
}

impl std::default::Default for Crate {
    fn default() -> Self {
        Self(parse_quote! { ::refield })
    }
}

impl Parse for Crate {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        input.parse().map(Self)
    }
}

impl ToTokens for Crate {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.0.to_tokens(tokens);
    }
}

/// The argument written as `default = ...`, or as `default(where T: Trait { ... })`
/// if it needs more than the struct promises.
#[derive(Debug)]
pub(super) struct Default {
    pub(super) where_clause: Option<WhereClause>,
    pub(super) value: Expr,
}

/// Reads the form in parentheses.
impl Parse for Default {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        Ok(Self {
            where_clause: Some(input.parse()?),
            // Only a block can be told apart from the end of the clause.
            value: Expr::Block(input.parse()?),
        })
    }
}

impl FromMeta for Default {
    fn from_meta(meta: &Meta) -> darling::Result<Self> {
        match meta {
            Meta::List(list) => Ok(list.parse_args()?),
            Meta::NameValue(value) => Ok(Self {
                where_clause: None,
                value: value.value.clone(),
            }),
            Meta::Path(_) => Err(darling::Error::unsupported_format("word")),
        }
        .map_err(|error| error.with_span(meta))
    }
}

/// A type written directly or as a string, read with the `Parsed` grammar.
#[derive(Debug)]
pub(super) struct TypeArg<Parsed>(pub(super) Parsed);

impl<Parsed: Parse> FromMeta for TypeArg<Parsed> {
    fn from_expr(expr: &Expr) -> darling::Result<Self> {
        match expr {
            // The contents of a string must satisfy the same grammar.
            Expr::Lit(ExprLit {
                lit: Lit::Str(lit), ..
            }) => Ok(Self(lit.parse()?)),
            // Invisible groups appear when the attribute is forwarded through
            // a `macro_rules!` fragment.
            Expr::Group(group) => Self::from_expr(&group.expr),
            // Attribute values parse as expressions; read their tokens again
            // with the grammar this argument expects.
            _ => Ok(Self(parse2(expr.to_token_stream())?)),
        }
    }
}

#[derive(Debug, Default, FromAttributes)]
#[darling(default, attributes(refield))]
pub(super) struct StructArgs {
    /// Whether the fields that do not say it read the source by reference.
    #[darling(rename = "ref")]
    pub(super) r#ref: bool,
    #[darling(rename = "crate")]
    pub(super) krate: Option<Crate>,
}

#[derive(Debug, Default, FromMeta)]
#[darling(default)]
pub(super) struct AliasArgs {
    #[darling(rename = "crate")]
    pub(super) krate: Option<Crate>,
    #[darling(rename = "as")]
    pub(super) r#as: Option<TypeArg<Path>>,
}

#[derive(Debug, Default, FromMeta)]
#[darling(default)]
pub(super) struct ImplArgs {
    #[darling(rename = "crate")]
    pub(super) krate: Option<Crate>,
}

#[derive(Debug, Default, FromMeta)]
#[darling(default)]
pub(super) struct FieldArgs {
    /// Whether to read the source by reference.
    #[darling(rename = "ref")]
    pub(super) r#ref: Option<bool>,
    pub(super) default: Option<SpannedValue<Override<Default>>>,
}
