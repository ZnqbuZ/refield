use darling::util::Override;
use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::{Attribute, Error, Field, Fields, Generics, Result};

use super::args::{FieldArgs, StructArgs, Thunk};
use super::common::{
    Bounded, Errors, ToStringExt, UniqueId, block, is_const, is_deprecated, lints, member, merge,
};
use super::companion::Companion;
use super::schema::{DefaultValue, FieldIr, Schema};

impl FieldIr {
    /// Returns what the schema contains about `field`. `args` are the arguments of the struct,
    /// which apply where the field has none.
    ///
    /// `errors` collects the errors in the attributes, and `helpers` the generated methods. If the
    /// field has a default such as `default = make_port()`, a method that returns this value is
    /// added. It becomes a method of the struct, so `make_port` has to be in scope where the struct
    /// is defined, and not where it is constructed.
    fn new(
        field: &Field,
        index: usize,
        args: &StructArgs,
        id: &UniqueId,
        errors: &mut Errors,
        helpers: &mut Vec<TokenStream>,
    ) -> Self {
        let Field {
            attrs, ty: Type, ..
        } = field;
        let member = member(field, index);
        let FieldArgs { r#ref, default } = merge(attrs, errors);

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
                    "__refield_default_{}__{}",
                    member.to_string(),
                    id,
                    span = Span::mixed_site().located_at(default.span())
                );
                let body = block(value);
                // The method is `pub` even if the field is private. Then the field itself is the
                // error where it cannot be used, and not the method.
                //
                // Only a method that returns the field needs `Sized`. The struct does not:
                // `struct Target<T: ?Sized> { value: T }` is valid. The parentheses around the
                // type are for Clippy. Without them, it complains that `T` has bounds in two
                // places, at the struct and here.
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

        Self {
            member,
            r#ref: Some(r#ref.unwrap_or(args.r#ref)),
            default,
            deprecated: is_deprecated(attrs),
        }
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
        id: &UniqueId,
    ) -> Result<(Self, Vec<TokenStream>)> {
        let mut errors = Errors::default();
        let args = merge(attrs, &mut errors);
        let mut helpers = Vec::new();
        let fields = fields
            .iter()
            .enumerate()
            .map(|(index, field)| FieldIr::new(field, index, &args, id, &mut errors, &mut helpers))
            .collect();
        errors.finish_with((Self { fields }, helpers))
    }

    /// Returns the schema of a struct with an invalid attribute. All fields get their values
    /// from one method, since it is not known what the user wants.
    ///
    /// The return type of this method contains the error. The compiler reports it there, and
    /// nothing more about the constructions, because it does not check a value whose type
    /// contains an error.
    pub fn invalid(fields: &Fields, id: &UniqueId, error: Error) -> (Self, Vec<TokenStream>) {
        let invalid = format_ident!("__refield_invalid__{}", id, span = Span::mixed_site());
        let error = error.into_compile_error();
        (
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
            },
            vec![quote! {
                #[doc(hidden)]
                pub const fn #invalid(
                    _: ::core::marker::PhantomData<fn() -> Self>,
                ) -> [(); { #error 0 }] {
                    loop {}
                }
            }],
        )
    }
}

/// Generates everything that `#[derive(Refield)]` adds to a struct: the method `check`, the
/// methods in `helpers`, which return the defaults of the fields, and the companion macro.
///
/// The method `check` identifies the struct. Its name is unique, so a type with this method is
/// the struct that the schema belongs to. `construct!` calls it, so that the schema of another
/// struct is an error. The compiler then shows the name of the method that is missing. That is why
/// the name says what the schema requires.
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
        //
        // This is `(Self,)`, because the compiler takes every function that returns `Self` for a
        // constructor. If the user calls a `Target::new` that does not exist, the compiler would
        // advise to call this method instead.
        tokens.extend(quote! {
            #[automatically_derived]
            #(#lints)*
            impl #impl_generics #Target #type_generics #where_clause {
                #[doc(hidden)]
                #[inline(always)]
                pub const fn #check(_: ::core::marker::PhantomData<fn() -> Self>) -> (Self,)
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
