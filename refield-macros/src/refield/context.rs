use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::{ImplItem, ItemImpl, Path};

use super::schema::nominal;

/// What a `#[refieldable] impl` block tells the constructions in it about `Self`: a macro
/// next to the block, which only they see.
pub struct Context {
    /// The struct that the block is for, if a path names it.
    pub Target: Option<Path>,
    /// The associated types that the block defines, with the structs that they are.
    ///
    /// They are keyed by name only. Whether `<Self as Trait>::Assoc` really is the type
    /// this block defines is decided by the schema identity check on the requested type,
    /// not by matching the trait's spelling here.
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
        // The request of a construction inside the block, now that its schema is known.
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
