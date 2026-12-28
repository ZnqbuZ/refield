use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Error, Member, Path, Result, Token, Type, TypePath};

use super::common::{associated, bare, is_self, parse, qs};

/// How a missing field value is produced.
pub enum DefaultValue {
    /// Bare `default` without an explicit expression: expands inline to `Default::default()`.
    Trait(Span),
    /// Custom `default = expr`: names the generated helper method.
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

/// One target field as carried by the companion macro's schema.
///
/// The schema only needs the target member and where its value comes from; the
/// field's type, visibility, and span were used while the helper method was
/// generated and are not retained.
pub struct FieldIr {
    pub member: Member,
    /// Whether the field reads the source by reference, or `None` if it does not read
    /// it at all, because its struct has an invalid attribute.
    pub r#ref: Option<bool>,
    pub default: Option<DefaultValue>,
    /// Whether the target field carries `#[deprecated]`. The definition site is
    /// the only place this can be observed: at the call site the macro would
    /// have to write the field name to read it, which is exactly the lint.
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

/// What the companion macro of a struct knows about it.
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

/// The companion macro path of a type that names a struct or type alias by
/// path.
pub fn nominal(Type: &Type) -> Option<Path> {
    match Type {
        Type::Path(TypePath {
            qself: None, path, ..
        }) => resolve(path).ok(),
        // A `$ty:ty` that a `macro_rules!` passes on.
        Type::Group(group) => nominal(&group.elem),
        _ => None,
    }
}

/// Returns the path of the companion macro that has the schema named by `path`, such as the path
/// after `as`. It has no generic arguments: `Model` for `Model<u8>`.
///
/// `Self` and an associated type are errors, because there is no macro with their name.
pub fn resolve(path: &Path) -> Result<Path> {
    if is_self(path) {
        return Err(Error::new(
            path.segments[0].ident.span(),
            "cannot resolve struct schema from `Self` alone; use a concrete schema path after `as`",
        ));
    }
    if let Some(segment) = associated(path) {
        return Err(Error::new_spanned(
            segment,
            "schema path after `as` cannot be an associated type",
        ));
    }
    Ok(bare(path))
}
