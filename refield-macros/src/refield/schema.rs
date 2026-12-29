use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Member, Result, Token};

use super::common::{parse, qs};

/// The default of a field.
pub enum DefaultValue {
    /// `default` without a value, which means `Default::default()`. The span is that of the
    /// attribute.
    Trait(Span),
    /// `default = value`. The identifier is the name of the generated method that returns the
    /// value.
    Helper(Ident),
}

impl Parse for DefaultValue {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let ident = input.parse::<Ident>()?;
        Ok(if ident == "default" {
            Self::Trait(ident.span())
        } else {
            Self::Helper(ident)
        })
    }
}

impl ToTokens for DefaultValue {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        match self {
            Self::Trait(span) => tokens.extend(qs! { *span => default }),
            Self::Helper(ident) => ident.to_tokens(tokens),
        }
    }
}

/// What the schema contains about a field. This is only what a construction needs. The type and
/// the visibility of the field, for example, are only needed for the method that returns the
/// default, which is generated together with the schema.
pub struct FieldIr {
    /// The name of the field, or its index in a tuple struct.
    pub member: Member,
    /// Whether the field stores a reference to the field of the source. If this is `None`, the
    /// field is not read from the source at all, because an attribute of the struct is invalid.
    pub r#ref: Option<bool>,
    /// The value without a source, or for `field: _`.
    pub default: Option<DefaultValue>,
    /// Whether the field has the attribute `#[deprecated]`. A construction cannot find this out
    /// itself, since it does not see the definition of the struct.
    pub deprecated: bool,
}

impl Parse for FieldIr {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input => {
            member: Member,
            (r#ref: Option<bool>),
            (default: Option<DefaultValue>),
            deprecated: bool,
        })
    }
}

impl ToTokens for FieldIr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            member,
            r#ref,
            default,
            deprecated,
        } = self;
        tokens.extend(quote! { { #member, (#r#ref), (#default), #deprecated } });
    }
}

/// What a construction has to know about the struct.
pub struct Schema {
    pub fields: Vec<FieldIr>,
}

impl Parse for Schema {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        Ok(Self {
            fields: input
                .parse_terminated(FieldIr::parse, Token![,])?
                .into_iter()
                .collect(),
        })
    }
}

impl ToTokens for Schema {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { fields } = self;
        tokens.extend(quote! { #(#fields),* });
    }
}
