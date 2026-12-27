use darling::util::Override;
use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Attribute, Field, Fields, Index, Member, Result, Token};

use super::args::{self, FieldArgs, StructArgs};
use super::codegen::Helper;
use super::utils::{Errors, ToStringExt, block, is_const, merge, parse, qs};

/// How a missing field value is produced.
pub(super) enum DefaultValue {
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
pub(super) struct FieldIr {
    pub(super) target: Member,
    /// Whether the field reads the source by reference.
    pub(super) r#ref: bool,
    pub(super) default: Option<DefaultValue>,
    /// Whether the target field carries `#[deprecated]`. The definition site is
    /// the only place this can be observed: at the call site the macro would
    /// have to write the field name to read it, which is exactly the lint.
    pub(super) deprecated: bool,
}

impl FieldIr {
    /// Extract what `field` says, with `base` for what it leaves to its struct.
    ///
    /// A custom `default` expression becomes an inherent helper method on the
    /// target struct, pushed to `helpers`, so it evaluates in the definition
    /// site's scope.
    fn new(
        field: &Field,
        index: usize,
        base: &StructArgs,
        check: &Ident,
        helpers: &mut Vec<TokenStream>,
    ) -> Result<Self> {
        let target = match &field.ident {
            // Always raw: a name that is no keyword in the edition of the struct
            // may be one in the edition of the caller, or the other way round.
            Some(ident) => Member::Named(Ident::new_raw(&ident.unraw().to_string(), ident.span())),
            None => Member::Unnamed(Index {
                index: index as u32,
                span: field.ty.span(),
            }),
        };

        let args = merge::<FieldArgs>(&field.attrs)?;

        let default = args.default.map(|default| match &*default {
            Override::Inherit => DefaultValue::Trait(default.span()),
            Override::Explicit(args::Default {
                where_clause,
                value,
            }) => {
                // The helper's name points at the user's expression in
                // diagnostics, but carries the macro's hygiene, so lints on
                // the name itself are not reported against user code.
                let helper = format_ident!(
                    "{check}_default_{}",
                    target.to_string(),
                    span = Span::mixed_site().located_at(default.span())
                );
                helpers.push(
                    Helper {
                        attrs: &field.attrs,
                        vis: &field.vis,
                        ident: &helper,
                        output: &field.ty,
                        where_clause: where_clause.as_ref(),
                        body: block(value),
                        konst: is_const(value),
                    }
                    .into_token_stream(),
                );
                DefaultValue::Helper(helper)
            }
        });
        // Only the path's last segment is compared, so renamed imports
        // of `deprecated` from `core` cannot hide it; a procedural macro
        // that injects the attribute downstream is still invisible here,
        // which conservatively means no `allow`.
        let deprecated = field.attrs.iter().any(|attr| {
            attr.path()
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "deprecated")
        });

        Ok(Self {
            target,
            r#ref: args.r#ref.unwrap_or(base.r#ref),
            default,
            deprecated,
        })
    }
}

impl Parse for FieldIr {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input => {
            target: Member,
            r#ref: bool,
            (default: Option<DefaultValue>),
            deprecated: bool,
        })
    }
}

impl ToTokens for FieldIr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            target,
            r#ref,
            default,
            deprecated,
        } = self;
        tokens.extend(quote! { { #target, #r#ref, (#default), #deprecated } });
    }
}

/// What the companion macro of a struct knows about it.
pub(super) struct Schema {
    pub(super) fields: Vec<FieldIr>,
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

impl Schema {
    /// Extract the schema of a struct and the helper methods that its fields call.
    ///
    /// If the struct's own `attrs` are invalid, the fields are still checked for
    /// errors that do not depend on them.
    pub(super) fn extract(
        fields: &Fields,
        attrs: &[Attribute],
        check: &Ident,
    ) -> Result<(Self, Vec<TokenStream>)> {
        let mut irs = Vec::new();
        let mut helpers = Vec::new();
        let mut errors = Errors::default();
        let base = errors.handle(merge(attrs)).unwrap_or_default();

        for (index, field) in fields.iter().enumerate() {
            irs.extend(errors.handle(FieldIr::new(field, index, &base, check, &mut helpers)));
        }

        errors.finish_with((Self { fields: irs }, helpers))
    }
}
