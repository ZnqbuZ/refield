use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::{ImplItem, ItemImpl, Path};

use super::schema::nominal;

/// Generates the macro that `refield!(Self { ... })` and `refield!(Self::Assoc { ... })` call
/// in an `impl` block with `#[refieldable]`. The macro is defined next to the block, where only
/// the code in the block can use it.
pub struct Context {
    /// The companion macro of the type that the block is for, or `None` if this type is not the
    /// path of a struct or of a type alias, such as `()`.
    pub Target: Option<Path>,
    /// The names of the associated types in the block, each with the companion macro of its
    /// type.
    pub assoc: Vec<(Ident, Path)>,
}

impl Context {
    pub fn new(item: &ItemImpl) -> Self {
        Self {
            Target: nominal(&item.self_ty),
            assoc: item
                .items
                .iter()
                .filter_map(|item| match item {
                    ImplItem::Type(item) => Some((item.ident.unraw(), nominal(&item.ty)?)),
                    _ => None,
                })
                .collect(),
        }
    }
}

impl ToTokens for Context {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { Target, assoc } = self;
        // A call of the companion macro `Target`, like `refield!` generates it for a struct
        // that is named in the construction.
        let call = |Target, Constructor: &dyn ToTokens| {
            quote! {
                #Target! {
                    @__refield_call
                    ($($Requested)+),
                    (#Constructor),
                    { $($body)* }
                }
            }
        };
        let this = match Target {
            Some(Target) => {
                let call = call(Target, &quote! { $Constructor });
                quote! {
                    (@self $Constructor:ident, ($($Requested:tt)+), { $($body:tt)* }) => {
                        #call
                    };
                }
            }
            None => quote! {
                (@self $($rest:tt)*) => {
                    ::core::compile_error!(
                        "cannot resolve struct schema from `Self` when the `impl` target type is not a struct or type alias path"
                    )
                };
            },
        };
        let assoc = assoc.iter().map(|(key, Target)| {
            let call = call(Target, Target);
            quote! {
                (@assoc #key, ($($Requested:tt)+), { $($body:tt)* }) => {
                    #call
                };
            }
        });
        tokens.extend(quote! {
            macro_rules! __refield_self_requires_a_refieldable_impl {
                #this
                #(#assoc)*
                (@assoc $($rest:tt)*) => {
                    ::core::compile_error!(
                        "cannot resolve associated type schema from `Self::Assoc` or `<Self as Trait>::Assoc`; define the associated type in this `#[refieldable] impl` block or specify `as Schema`"
                    )
                };
            }
        });
    }
}
