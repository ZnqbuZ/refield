use darling::util::Override;
use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Attribute, Field, Fields, Generics, Result, Visibility};

use super::args::{FieldArgs, StructArgs, Thunk};
use super::common::{
    Bounded, Errors, ToStringExt, UniqueId, block, is_const, is_deprecated, lints, member, merge,
    parse, qs,
};
use super::schema::{DefaultValue, FieldIr, Schema};

impl FieldIr {
    /// Extract what `field` says, with `args` for what it leaves to its struct,
    /// and add the method of a custom default to `helpers`.
    ///
    /// The method is an inherent one of the target struct, so the default
    /// evaluates in the definition site's scope.
    fn new(
        field: &Field,
        index: usize,
        args: &StructArgs,
        check: &Ident,
        helpers: &mut Vec<TokenStream>,
    ) -> Result<Self> {
        let Field {
            attrs,
            vis,
            ty: Type,
            ..
        } = field;
        let member = member(field, index);
        let FieldArgs { r#ref, default } = merge(attrs)?;

        let default = default.map(|default| match &*default {
            Override::Inherit => DefaultValue::Trait(default.span()),
            Override::Explicit(Bounded {
                bounds,
                code: Thunk(value),
            }) => {
                let lints = lints(attrs);
                let konst = is_const(value).then(|| quote! { const });
                // The name points at the user's expression in diagnostics, but
                // carries the macro's hygiene, so lints on the name itself are
                // not reported against user code.
                let helper = format_ident!(
                    "{check}_default_{}",
                    member.to_string(),
                    span = Span::mixed_site().located_at(default.span())
                );
                let body = block(value);
                // The body is the user's expression, so only the lints of the
                // generated signature are allowed. Lints on the generated name
                // (`non_snake_case`, `dead_code`) never reach the user: the name
                // carries the macro's hygiene.
                //
                // `struct Target<T: ?Sized> { value: T }` still derives: only a
                // method that returns the field needs it to be `Sized`. Clippy
                // compares the source text of the type with the parameters that
                // have a bound where they are declared. In parentheses it is the
                // text of the derive.
                helpers.push(quote! {
                    #[doc(hidden)]
                    #[inline(always)]
                    #(#lints)*
                    #[allow(private_interfaces, private_bounds)]
                    #vis #konst fn #helper(_: ::core::marker::PhantomData<Self>) -> #Type
                    where
                        #(#bounds,)*
                        (#Type): ::core::marker::Sized,
                    {
                        #body
                    }
                });
                DefaultValue::Helper(helper)
            }
        });

        Ok(Self {
            member,
            r#ref: Some(r#ref.unwrap_or(args.r#ref)),
            default,
            deprecated: is_deprecated(&field.attrs),
        })
    }
}

impl Schema {
    /// Extract the schema of a struct and the helper methods that its fields call.
    ///
    /// If the struct's own `attrs` are invalid, the fields are still checked for
    /// errors that do not depend on them.
    pub fn extract(
        fields: &Fields,
        attrs: &[Attribute],
        check: &Ident,
    ) -> Result<(Self, Vec<TokenStream>)> {
        let mut errors = Errors::default();
        let args = errors.handle(merge(attrs)).unwrap_or_default();
        let mut helpers = Vec::new();
        let fields = fields
            .iter()
            .enumerate()
            .filter_map(|(index, field)| {
                errors.handle(FieldIr::new(field, index, &args, check, &mut helpers))
            })
            .collect();
        errors.finish_with((Self { fields }, helpers))
    }

    /// The schema of a struct with an invalid attribute. Nothing is known about
    /// the values of the fields, so they all come from the method `invalid`.
    pub fn invalid(fields: &Fields, invalid: &Ident) -> Self {
        Self {
            fields: fields
                .iter()
                .enumerate()
                .map(|(index, field)| FieldIr {
                    member: member(field, index),
                    r#ref: None,
                    default: Some(DefaultValue::Helper(invalid.clone())),
                    deprecated: is_deprecated(&field.attrs),
                })
                .collect(),
        }
    }
}

/// The companion macro of a `#[derive(Refield)]` struct or of a
/// `#[refieldable] type` alias, which hands its [`Schema`] to `construct!`.
///
/// Both carry the same schema; the only difference is which constructor the
/// direct (body-only) arm uses. An alias calls its target's `@__refield_alias`
/// arm at the alias definition site, which hands the schema to `companion!` to
/// generate an alias companion macro with its own identity.
pub struct Companion {
    pub vis: Visibility,
    pub ident: Ident,
    pub check: Ident,
    pub schema: Schema,
}

impl Parse for Companion {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input =>
            (vis: Visibility),
            ident: Ident,
            check: Ident,
            [schema: Schema],
        )
    }
}

impl ToTokens for Companion {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            vis,
            ident,
            check,
            schema,
        } = self;
        let span = ident.span();

        // `$vis use` cannot reexport a macro from the crate unless it is exported.
        let export = matches!(vis, Visibility::Public(_)).then(|| {
            quote! {
                #[allow(non_local_definitions)]
                #[macro_export]
            }
        });
        // These determine all of the arms, and the name of `check` already covers
        // every token of the struct with its position.
        let name = format_ident!(
            "__refield__{}",
            UniqueId::new(ident, &quote! { #ident #check }),
            span = Span::mixed_site().located_at(span)
        );
        let arms = {
            // Every constructing arm hands `construct!` the same schema. They only
            // differ in the requested type and the path of the literal.
            let construct = |Requested: &dyn ToTokens, Constructor: &dyn ToTokens| {
                qs! { span =>
                    $crate::construct! {
                        #check,
                        [ #schema ],
                        (#Requested),
                        (#Constructor),
                        { $($body)* }
                    }
                }
            };
            let call = construct(
                &qs! { span => $($Requested)+ },
                &qs! { span => $($Constructor)+ },
            );
            let direct = construct(ident, ident);

            qs! { span =>
                (@__refield_call ($($Requested:tt)+), ($($Constructor:tt)+), { $($body:tt)* }) => {
                    #call
                };
                (@__refield_alias ($($vis:tt)*), $ident:tt) => {
                    $crate::companion! {
                        ($($vis)*),
                        $ident,
                        #check,
                        [ #schema ]
                    }
                };
                ($($body:tt)*) => {
                    #direct
                };
            }
        };

        tokens.extend(qs! { span =>
            #[doc(hidden)]
            #export
            macro_rules! #name {
                #arms
            }
            #[doc(hidden)]
            #vis use #name as #ident;
        });
    }
}

/// What is generated for a struct: the identity method, the field helpers, and
/// the companion macro.
///
/// The methods live on the struct itself, so custom defaults evaluate in the
/// definition site's generic scope and can reach private items. Every schema
/// name maps to exactly one identity method, so `construct!` can require that
/// the constructed value belongs to the requested type before returning it.
pub struct DerivedStruct {
    pub attrs: Vec<Attribute>,
    pub generics: Generics,
    pub helpers: Vec<TokenStream>,
    pub companion: Companion,
}

impl ToTokens for DerivedStruct {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            attrs,
            generics,
            helpers,
            companion,
        } = self;
        let Companion { ident, check, .. } = companion;
        let lints = lints(attrs);
        let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
        // As in the output of the built-in derives, naming a deprecated struct
        // here is no use of it.
        let Target = {
            let mut ident = ident.clone();
            ident.set_span(Span::call_site().located_at(ident.span()));
            ident
        };
        // `construct!` passes the same `PhantomData<Self>` marker to the
        // identity check and to every helper call, so they all infer the same
        // generic arguments. The value is only named in dead code, where its
        // type becomes the type of the literal.
        tokens.extend(quote! {
            #[automatically_derived]
            #(#lints)*
            impl #impl_generics #Target #type_generics #where_clause {
                #[doc(hidden)]
                #[inline(always)]
                #[allow(private_interfaces, private_bounds)]
                pub const fn #check(_: ::core::marker::PhantomData<Self>) -> Self
                where
                    Self: ::core::marker::Sized,
                {
                    ::core::panic!("refield: internal placeholder evaluated")
                }
                #(#helpers)*
            }
            #companion
        });
    }
}
