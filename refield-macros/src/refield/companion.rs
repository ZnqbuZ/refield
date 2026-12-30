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
    /// The name of the struct. This is `ident`, except for an alias.
    pub Struct: Ident,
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
            Struct: Ident,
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
            Struct,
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
            // The call of `construct!`. The arms only differ in what follows the schema: the
            // paths of the type, and the body. `Target! { ... }` names no type.
            let construct = |call| {
                qs! { span =>
                    $crate::construct! { #ident, #Struct, #check, [ #schema ], #call }
                }
            };
            let call = construct(qs! { span => $($call)* });
            let direct = construct(qs! { span => (), { $($body)* } });

            // The arms are for `refield!(Target { ... })`, for `#[refieldable]` on an alias of the
            // type, and for `Target! { ... }`.
            qs! { span =>
                (@__refield_call $($call:tt)*) => {
                    #call
                };
                (@__refield_alias ($($vis:tt)*), $ident:tt) => {
                    $crate::companion! {
                        ($($vis)*),
                        $ident,
                        #Struct,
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
