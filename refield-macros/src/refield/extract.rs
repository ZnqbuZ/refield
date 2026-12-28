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
    /// Returns what the schema contains about `field`. `args` are the arguments of the struct,
    /// which apply where the field has none.
    ///
    /// `helpers` collects the generated methods. If the field has a default such as
    /// `default = make_port()`, a method that returns this value is added. It becomes a method
    /// of the struct, so `make_port` has to be in scope where the struct is defined, and not
    /// where it is constructed.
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
                // Errors about this name point to the default that the user has written. Lints
                // about names, such as `non_snake_case`, ignore it, because of `mixed_site`.
                let helper = format_ident!(
                    "{check}_default_{}",
                    member.to_string(),
                    span = Span::mixed_site().located_at(default.span())
                );
                let body = block(value);
                // The body is code of the user, so this only allows lints about the signature.
                //
                // Only a method that returns the field needs `Sized`. The struct does not:
                // `struct Target<T: ?Sized> { value: T }` is valid. The parentheses around the
                // type are for Clippy. Without them, it complains that `T` has bounds in two
                // places, at the struct and here.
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
            deprecated: is_deprecated(attrs),
        })
    }
}

impl Schema {
    /// Returns the schema of a struct, and the methods that return the defaults of its fields.
    ///
    /// If `attrs`, the attributes of the struct, are invalid, the attributes of the fields are
    /// checked all the same, so that the user sees all errors at once.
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

    /// Returns the schema of a struct with an invalid attribute. All fields get their values
    /// from the method `invalid`, since it is not known what the user wants.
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

/// Generates the companion macro of a struct with `#[derive(Refield)]`, or of a type alias with
/// `#[refieldable]`. The macro contains the schema and passes it to `construct!`.
pub struct Companion {
    pub vis: Visibility,
    pub ident: Ident,
    /// The name of the method that identifies the struct. See [`DerivedStruct`].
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

        // `pub use` only works for a macro that is exported.
        let export = matches!(vis, Visibility::Public(_)).then(|| {
            quote! {
                #[allow(non_local_definitions)]
                #[macro_export]
            }
        });
        // Two different companion macros never have the same `ident` and `check`, so the hash
        // does not need to cover the whole macro.
        let name = format_ident!(
            "__refield__{}",
            UniqueId::new(ident, &quote! { #ident #check }),
            span = Span::mixed_site().located_at(span)
        );
        let arms = {
            // The call of `construct!`. The arms only differ in the type of the value and in
            // the path of the struct literal.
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

            // The arms are for `refield!(Target { ... })`, for `#[refieldable]` on an alias of the
            // type, and for `Target! { ... }`.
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

/// Generates everything that `#[derive(Refield)]` adds to a struct: the method `check`, the
/// methods in `helpers`, which return the defaults of the fields, and the companion macro.
///
/// The method `check` identifies the struct. Its name is unique, so a type with this method is
/// the struct that the schema belongs to. `construct!` calls it, so that the schema of another
/// struct is an error.
///
/// The defaults are methods of the struct, so that they can use its generic parameters, and
/// everything that is in scope at its definition, such as private functions.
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
        // With this span, the compiler does not warn here if the struct is deprecated. The
        // built-in derives do the same.
        let Target = {
            let mut ident = ident.clone();
            ident.set_span(Span::call_site().located_at(ident.span()));
            ident
        };
        // The parameter carries the generic arguments of the struct. See `marker` in
        // [`ConstructInput::expand`](super::construct::ConstructInput::expand). The method
        // never runs. It is only called in dead code, where its return type matters.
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
