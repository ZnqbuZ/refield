use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Result, Visibility};

use super::common::{UniqueId, parse, qs};
use super::schema::Schema;

/// Generates the companion macro of a struct with `#[derive(Refield)]`, or of a type alias with
/// `#[refieldable]`. The macro contains the schema and passes it to `construct!`.
pub struct Companion {
    pub vis: Visibility,
    pub ident: Ident,
    /// The name of the method that identifies the struct. See
    /// [`DerivedStruct`](super::derive::DerivedStruct).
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
