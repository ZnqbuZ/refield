use darling::util::Override;
use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{
    Attribute, Data, DataStruct, DeriveInput, Error, Field, Generics, Index, Member, Result,
};

use super::args::{FieldArgs, StructArgs, Thunk};
use super::common::{Bounded, Errors, ToStringExt, UniqueId, block, is_const, lints, merge};
use super::companion::Companion;
use super::schema::{DefaultValue, FieldIr, Schema};

/// Generates everything that `#[derive(Refield)]` adds to a struct: the method `check`, the
/// methods in `helpers`, which return the defaults of the fields, and the companion macro.
///
/// The method `check` identifies the struct. Its name is unique, so a type with this method is
/// the struct that the schema belongs to. `construct!` calls it, so that the schema of another
/// struct is an error. See [`ConstructInput::expand`](super::construct::ConstructInput::expand).
/// The compiler shows the name of the method in some notes. That is why the name says what the
/// schema requires.
///
/// The defaults are methods of the struct, so that they can use its generic parameters, and
/// everything that is in scope at its definition, such as private functions.
pub struct DerivedStruct {
    attrs: Vec<Attribute>,
    generics: Generics,
    helpers: Vec<TokenStream>,
    companion: Companion,
}

/// Parses the struct that the derive is on.
impl Parse for DerivedStruct {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let raw = input.cursor().token_stream();
        let DeriveInput {
            attrs,
            vis,
            ident,
            generics,
            data,
        } = input.parse()?;
        let Data::Struct(DataStruct { fields, .. }) = data else {
            return Err(Error::new(
                Span::call_site(),
                "`#[derive(Refield)]` and `#[refieldable]` do not support enums and unions",
            ));
        };

        let id = UniqueId::new(&ident, &raw);
        // Collects the errors in the attributes of the struct and of all fields, so that the user
        // sees all of them at once.
        let mut errors = Errors::default();
        let args = merge::<StructArgs>(&attrs, &mut errors);
        let mut helpers = Vec::new();
        let mut fields = fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let Field {
                    attrs,
                    ident,
                    ty: Type,
                    ..
                } = field;
                let member = match ident {
                    // The identifier is always raw. The struct and the literal may be in crates
                    // with different editions, so the name can be a keyword in only one of them.
                    Some(ident) => {
                        Member::Named(Ident::new_raw(&ident.unraw().to_string(), ident.span()))
                    }
                    None => Member::Unnamed(Index {
                        index: index as u32,
                        span: Type.span(),
                    }),
                };
                let FieldArgs { r#ref, default } = merge(attrs, &mut errors);

                let default = default.map(|default| match &*default {
                    Override::Inherit => DefaultValue::Trait(default.span()),
                    Override::Explicit(Bounded {
                        bounds,
                        code: Thunk(value),
                    }) => {
                        let lints = lints(attrs);
                        let konst = is_const(value).then(|| quote! { const });
                        // Errors about this name point to the default that the user has written.
                        // Lints about names, such as `non_snake_case`, ignore it, because of
                        // `mixed_site`.
                        let helper = format_ident!(
                            "__refield_default_{}__{}",
                            member.to_string(),
                            id,
                            span = Span::mixed_site().located_at(default.span())
                        );
                        let body = block(value);
                        // The method is `pub` even if the field is private. Then the field itself
                        // is the error where it cannot be used, and not the method.
                        //
                        // Only a method that returns the field needs `Sized`. The struct does not:
                        // `struct Target<T: ?Sized> { value: T }` is valid. The parentheses around
                        // the type are for Clippy. Without them, it complains that `T` has bounds
                        // in two places, at the struct and here.
                        helpers.push(quote! {
                            #[doc(hidden)]
                            #[inline(always)]
                            #(#lints)*
                            pub #konst fn #helper(_: ::core::marker::PhantomData<fn() -> Self>) -> #Type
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

                FieldIr {
                    member,
                    r#ref: Some(r#ref.unwrap_or(args.r#ref)),
                    default,
                    deprecated: attrs.iter().any(|attr| attr.path().is_ident("deprecated")),
                }
            })
            .collect::<Vec<_>>();

        // If an attribute is invalid, it is not known what the user wants. So all fields get their
        // values from one method instead, and the errors are in its return type. The compiler
        // reports them there, and nothing more about the constructions, because it does not check
        // a value whose type contains an error.
        if let Err(error) = errors.finish_with(()) {
            let invalid = format_ident!("__refield_invalid__{}", id, span = Span::mixed_site());
            for field in &mut fields {
                field.r#ref = None;
                field.default = Some(DefaultValue::Helper(invalid.clone()));
            }
            let error = error.into_compile_error();
            helpers = vec![quote! {
                #[doc(hidden)]
                pub const fn #invalid(
                    _: ::core::marker::PhantomData<fn() -> Self>,
                ) -> [(); { #error 0 }] {
                    loop {}
                }
            }];
        }

        Ok(Self {
            attrs,
            generics,
            helpers,
            companion: Companion {
                vis,
                ident: ident.clone(),
                Struct: ident,
                check: format_ident!(
                    "__refield_requires_the_struct__{}",
                    id,
                    span = Span::mixed_site()
                ),
                schema: Schema { fields },
            },
        })
    }
}

impl ToTokens for DerivedStruct {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            attrs,
            generics,
            helpers,
            companion,
        } = self;
        let Companion { Struct, check, .. } = companion;
        let lints = lints(attrs);
        let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
        // With this span, the compiler does not warn here if the struct is deprecated. The
        // built-in derives do the same.
        let Struct = {
            let mut Struct = Struct.clone();
            Struct.set_span(Span::call_site().located_at(Struct.span()));
            Struct
        };
        // The parameter carries the generic arguments of the struct. See `marker` in
        // [`ConstructInput::expand`](super::construct::ConstructInput::expand). The method
        // never runs. It is only called in dead code, where its return type matters. The type
        // parameter has a hidden name, because the struct can have one with any other name.
        tokens.extend(quote! {
            #[automatically_derived]
            #(#lints)*
            impl #impl_generics #Struct #type_generics #where_clause {
                #[doc(hidden)]
                #[inline(always)]
                pub const fn #check<__RefieldAny>(
                    _: ::core::marker::PhantomData<fn() -> Self>,
                ) -> (Self, __RefieldAny)
                where
                    Self: ::core::marker::Sized,
                {
                    loop {}
                }
                #(#helpers)*
            }
            #companion
        });
    }
}
