use darling::FromMeta;
use darling::ast::NestedMeta;
use darling::util::{Override, parse_attribute_to_meta_list};
use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Error, Expr, Field, Fields, Index, Member, Result, Token, UnOp};

use super::args::{FieldArgs, StructArgs};
use super::codegen::Helper;
use super::utils::{block, combine, format, is_refield, member_to_string, parse, qs};

/// How a missing field value is produced.
pub(super) enum DefaultRule {
    /// No default value.
    None,
    /// Bare `default` or `skip` without an explicit expression: expands inline to `Default::default()`.
    Trait(Span),
    /// Custom `default = expr`: names the generated helper method.
    Method(Ident),
}

impl Parse for DefaultRule {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        if input.is_empty() {
            return Ok(Self::None);
        }
        if input.peek(Token![fn]) {
            input.parse::<Token![fn]>()?;
            return Ok(Self::Method(Ident::parse_any(input)?));
        }
        let keyword = input.parse::<Ident>()?;
        if keyword != "default" {
            return Err(Error::new(keyword.span(), "expected `default` or `fn`"));
        }
        Ok(Self::Trait(keyword.span()))
    }
}

impl ToTokens for DefaultRule {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        match self {
            Self::None => {}
            Self::Trait(span) => tokens.extend(qs! { *span => default }),
            Self::Method(ident) => tokens.extend(qs! { ident.span() => fn #ident }),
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
    pub(super) source: Member,
    pub(super) skip: bool,
    pub(super) default: DefaultRule,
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
        let target = field.ident.clone().map(Member::Named).unwrap_or_else(|| {
            Index {
                index: index as u32,
                span: field.ty.span(),
            }
            .into()
        });

        // The attributes of a field add up to one rule.
        let args = {
            let mut errors = None;
            let mut metas = Vec::new();
            for attr in field.attrs.iter().filter(|attr| is_refield(attr)) {
                match parse_attribute_to_meta_list(attr)
                    .map_err(Error::from)
                    .and_then(|list| NestedMeta::parse_meta_list(list.tokens))
                {
                    Ok(list) => metas.extend(list),
                    Err(error) => combine(&mut errors, error),
                }
            }
            let args = FieldArgs::from_list(&metas).unwrap_or_else(|error| {
                combine(&mut errors, error.into());
                FieldArgs::default()
            });
            if let Some(errors) = errors {
                return Err(errors);
            }
            args
        };

        let skip = args.skip.is_present();
        let source = match (&args.name, &base.name) {
            (Some(name), _) => format(name, &target)?,
            (None, Some(name)) if !skip => format(name, &target)?,
            _ => target.clone(),
        };
        let default = match &args.default {
            Some(default) => match &**default {
                Override::Inherit => DefaultRule::Trait(default.span()),
                Override::Explicit(expr) => {
                    let expr = &expr.0;
                    // The helper's name points at the user's expression in
                    // diagnostics, but carries the macro's hygiene, so lints on
                    // the name itself are not reported against user code.
                    let ident = format_ident!(
                        "{check}_default_{}",
                        member_to_string(&target),
                        span = Span::mixed_site().located_at(expr.span())
                    );
                    // A literal, possibly negated, can always be `const`.
                    let konst = args.konst.is_present()
                        || base.konst.is_present()
                        || match expr {
                            Expr::Lit(_) => true,
                            Expr::Unary(unary) => {
                                matches!(unary.op, UnOp::Neg(_) | UnOp::Not(_))
                                    && matches!(&*unary.expr, Expr::Lit(_))
                            }
                            _ => false,
                        };
                    helpers.push(
                        Helper {
                            vis: &field.vis,
                            ident: &ident,
                            output: &field.ty,
                            body: block(expr),
                            bounds: &args
                                .bounds
                                .iter()
                                .flat_map(|bounds| bounds.iter().cloned())
                                .collect::<Vec<_>>(),
                            konst,
                        }
                        .into_token_stream(),
                    );
                    DefaultRule::Method(ident)
                }
            },
            None if skip => DefaultRule::Trait(args.skip.span()),
            None => DefaultRule::None,
        };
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
            source,
            skip,
            default,
            deprecated,
        })
    }

    /// Extract the schema of every field and the helper methods that they call.
    pub(super) fn extract(
        fields: &Fields,
        base: &StructArgs,
        check: &Ident,
    ) -> Result<(Vec<Self>, Vec<TokenStream>)> {
        let mut result = Vec::new();
        let mut helpers = Vec::new();
        let mut errors = None;

        // A unit struct has no field to validate the struct-level `name`
        // pattern against, but an invalid pattern is still a user error.
        if fields.is_empty()
            && let Some(name) = &base.name
            && let Err(error) = format(
                name,
                &Member::Named(format_ident!("__refield", span = name.span())),
            )
        {
            combine(&mut errors, error);
        }

        for (index, field) in fields.iter().enumerate() {
            match Self::new(field, index, base, check, &mut helpers) {
                Ok(field) => result.push(field),
                Err(error) => combine(&mut errors, error),
            }
        }

        match errors {
            Some(errors) => Err(errors),
            None => Ok((result, helpers)),
        }
    }
}

impl Parse for FieldIr {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input => {
            target: Member,
            source: Member,
            skip: bool,
            (default: DefaultRule),
            deprecated: bool,
        })
    }
}

impl ToTokens for FieldIr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            target,
            source,
            skip,
            default,
            deprecated,
        } = self;
        tokens.extend(quote! { { #target, #source, #skip, (#default), #deprecated } });
    }
}
