use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens, format_ident, quote};
use std::collections::BTreeMap;
use syn::ext::IdentExt;
use syn::{ImplItem, ItemImpl, Path};

use super::call::Callee;

/// Generates the macro that `refield!(Self { ... })` and `refield!(Self::Assoc { ... })` call
/// in an `impl` block with `#[refieldable]`. The macro is defined next to the block, where only
/// the code in the block can use it.
pub struct Context {
    /// The types of the block, each with the path of its companion macro. The names are `Self`
    /// and those of the associated types. A type without a companion macro, such as `()`, is
    /// left out.
    pub types: BTreeMap<Ident, Path>,
}

impl Context {
    pub fn new(item: &ItemImpl) -> Self {
        let callees = item
            .items
            .iter()
            .filter_map(|item| match item {
                ImplItem::Type(item) => Some((item.ident.unraw(), Callee::new(&item.ty)?)),
                _ => None,
            })
            .chain(Callee::new(&item.self_ty).map(|callee| (format_ident!("Self"), callee)))
            .collect::<BTreeMap<_, _>>();
        Self {
            types: callees
                .iter()
                .filter_map(|(name, mut callee)| {
                    // Follows definitions by other types of the block, such as
                    // `type Output = Self`. The types are found by their names alone, so
                    // `type Config = <Self as Base>::Config`, which is a type of another trait,
                    // leads back to itself. After as many steps as there are types, every
                    // definition has either ended or led in a circle.
                    for _ in &callees {
                        match callee {
                            Callee::Companion(path) => return Some((name.clone(), path.clone())),
                            Callee::Context(other) => callee = callees.get(other)?,
                        }
                    }
                    None
                })
                .collect(),
        }
    }
}

impl ToTokens for Context {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { types } = self;
        let arms = types.iter().map(|(name, path)| {
            // The struct literal is written with `Self` if the user has written it. But
            // `<Self as Trait>::Assoc { ... }` is unstable (E0658), so for an associated type,
            // the literal is written with the type that defines it.
            let Constructor = if name == "Self" {
                quote! { $Constructor }
            } else {
                quote! { (#path) }
            };
            quote! {
                (#name $Requested:tt, $Constructor:tt, $body:tt) => {
                    #path! { @__refield_call $Requested, #Constructor, $body }
                };
            }
        });
        tokens.extend(quote! {
            macro_rules! __refield_self_requires_a_refieldable_impl {
                #(#arms)*
                (Self $($call:tt)*) => {
                    ::core::compile_error!(
                        "cannot resolve struct schema from `Self` when the `impl` target type is not a struct or type alias path"
                    )
                };
                ($($call:tt)*) => {
                    ::core::compile_error!(
                        "cannot resolve associated type schema from `Self::Assoc` or `<Self as Trait>::Assoc`; define the associated type in this `#[refieldable] impl` block or specify `as Schema`"
                    )
                };
            }
        });
    }
}
