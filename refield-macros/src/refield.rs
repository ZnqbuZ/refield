mod args;
mod call;
mod common;
mod companion;
mod construct;
mod context;
mod derive;
mod entry;
mod schema;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{
    Attribute, Error, ImplItem, Item, ItemStruct, PathArguments, Result, Type, TypePath,
    parse_quote, parse2,
};

use args::AliasArgs;
use call::{CallInput, Callee, Paths};
use common::{Errors, UniqueId, attributed, bare, is_own, merge, qs};
use companion::Companion;
use construct::{ConstructInput, PreparedInput, around};
use context::{ContextInput, Definition};
use derive::DerivedStruct;

/// The name of the attribute that configures the macros, as in `#[refield(default)]`.
const NAME: &str = "refield";

pub fn proc(args: TokenStream, input: TokenStream) -> TokenStream {
    let (output, error) = match parse2(input.clone()) {
        // If the arguments are invalid, the derive reports that, together with the errors in the
        // attributes of the fields. It also reports an enum or a union.
        Ok(Item::Struct(_) | Item::Enum(_) | Item::Union(_)) => (
            attributed(
                &qs! { Span::call_site() => #[derive($crate::Refield)] },
                &quote! { #[refield(#args)] #input },
            ),
            None,
        ),
        Ok(Item::Type(mut alias)) => {
            // An alias has no derive, so the attributes are read and removed here.
            alias.attrs.insert(0, parse_quote! { #[refield(#args)] });
            let mut errors = Errors::default();
            let AliasArgs { r#as } = merge(&alias.attrs, &mut errors);
            let mut error = errors.finish_with(()).err();
            alias.attrs.retain(|attr| !is_own(attr));
            // The generic arguments in `as = Target<u32>` are not needed: the struct literal is
            // written with the alias, and a macro has none. If there is an error in the
            // arguments, the target may be missing because of it, so only the first error is
            // reported.
            let Target = r#as
                .map(Type::Path)
                .iter()
                .chain([&*alias.ty])
                .find_map(|Type| match Callee::new(Type) {
                    Some(Callee::Companion(path)) => Some(path),
                    _ => {
                        error.get_or_insert_with(|| {
                            Error::new_spanned(
                                Type,
                                "`refieldable` type aliases must alias a struct or type alias path, \
                                or specify `#[refieldable(as = Schema)]`",
                            )
                        });
                        None
                    }
                });
            // Calls the companion macro of the target. This passes its schema to `companion!`,
            // which generates the companion macro of the alias. The call stands next to the
            // alias, so the path of the target only has to be valid there, and not where the
            // alias is constructed.
            let companion = Target.map(|Target| {
                let (vis, ident) = (&alias.vis, &alias.ident);
                quote! {
                    #Target! {
                        @__refield_alias
                        (#vis),
                        #ident
                    }
                }
            });
            (quote! { #alias #companion }, error)
        }
        Ok(Item::Impl(item)) => {
            // `#[refield(...)]` configures a struct or an alias, so it is an error on the block and
            // in it. The compiler would suggest a missing `derive`. So the name gets a meaning
            // here, `misplaced`, which reports the error. For a struct in the block that has a
            // derive, the attribute of the derive hides this meaning.
            //
            // `$crate` needs a `macro_rules!`. For the compiler, its output is code of the user, so
            // it would warn about a `use` in there that is unused. So there is a second `use`,
            // which uses the first one. It is not in the output of a `macro_rules!`, and causes no
            // warning if there is no such attribute in the block.
            let misplaced = attributed(
                &qs! { Span::call_site() => use $crate::misplaced as __refield_misplaced; },
                &TokenStream::new(),
            );
            // The macro that calls `context!` with the types of the block. It is defined next to the
            // block, where only the code in the block can call it.
            let context = {
                let This = &item.self_ty;
                let types = item.items.iter().filter_map(|item| match item {
                    ImplItem::Type(item) => {
                        let (attrs, ident, Type) = (&item.attrs, &item.ident, &item.ty);
                        let (_, parameters, _) = item.generics.split_for_impl();
                        Some(quote! { #(#attrs)* (#ident #parameters, #Type) })
                    }
                    _ => None,
                });
                qs! { Span::call_site() =>
                    macro_rules! __refield_self_requires_a_refieldable_impl {
                        ($($construction:tt)*) => {
                            $crate::context! { [(Self, #This), #(#types),*], $($construction)* }
                        };
                    }
                }
            };
            (
                quote! {
                    const _: () = {
                        #misplaced
                        use __refield_misplaced as refield;
                        #context
                        #item
                    };
                },
                (!args.is_empty()).then(|| {
                    Error::new_spanned(&args, "`refieldable` takes no arguments on `impl` blocks")
                }),
            )
        }
        Ok(_) => (
            input,
            Some(Error::new(
                Span::call_site(),
                "`refieldable` can only be applied to structs, type aliases, or `impl` blocks",
            )),
        ),
        Err(error) => (input, Some(error)),
    };
    let error = error.map(Error::into_compile_error);
    quote! { #output #error }
}

pub fn derive(input: TokenStream) -> Result<TokenStream> {
    parse2::<DerivedStruct>(input).map(ToTokens::into_token_stream)
}

pub fn call(input: TokenStream) -> Result<TokenStream> {
    let CallInput {
        Requested,
        Schema,
        body,
    } = parse2(input)?;
    let Some(callee) = Callee::new(&Type::Path(Schema.clone())) else {
        return Err(Error::new_spanned(
            Schema,
            "associated types require an explicit schema `refield!(<Type as Trait>::Assoc as Schema { ... })` or an enclosing `#[refieldable] impl` block",
        ));
    };
    let mut paths = Paths {
        outer: Span::call_site(),
        list: Requested.into_iter().chain([Schema]).collect(),
    };
    // `construct!` calls methods of the types, as in `Model::<u8>::method()`, where generic
    // arguments need the `::`. In `<Model<u8> as Trait>::Assoc`, everything between the outer `<`
    // and `>` stays as it is, because this part is written as a type in an expression, too.
    for TypePath { qself, path, .. } in &mut paths.list {
        for segment in path
            .segments
            .iter_mut()
            .skip(qself.as_ref().map_or(0, |qself| qself.position))
        {
            if let PathArguments::AngleBracketed(arguments) = &mut segment.arguments {
                arguments.colon2_token.get_or_insert_with(Default::default);
            }
        }
    }
    Ok(callee.call(&paths, &body))
}

/// Finds the struct for a construction that names a type of the annotated `impl` block around it.
pub fn context(input: TokenStream) -> Result<TokenStream> {
    let ContextInput {
        mut types,
        name,
        mut paths,
        body,
    } = parse2(input)?;
    if let Some(output) = applied(
        types.iter().map(|definition| &definition.attrs),
        types
            .iter()
            .map(|Definition { name, Type, .. }| quote! { (#name, #Type) }),
        &quote! { context },
        &quote! { #name, #paths, #body },
    ) {
        return Ok(output);
    }

    let name = name.ident.unraw();
    // Follows definitions by other types of the block, such as `type Output = Self`. The types
    // are found by their names alone, so `type Config = <Self as Base>::Config`, which is a
    // type of another trait, leads back to itself. Each definition is used only once, so this
    // ends as well.
    let mut next = name.clone();
    let mut Constructor = None::<TypePath>;
    let mut incomplete = true;
    while let Some(index) = types
        .iter()
        .position(|Definition { name, .. }| name.ident.unraw() == next)
    {
        let Definition { name, Type, .. } = types.swap_remove(index);
        // The struct literal has the last path. It only contains `<Self as Trait>::Assoc` as a
        // type, which is not complete without its generic arguments. As long as they are left
        // out, the path of the definition is `Constructor`, the new last path, and the compiler
        // infers them. The macro cannot write a `_` for each of them instead, because it does
        // not know how many there are: `Assoc` can also be the type of another trait.
        incomplete &= !name.arguments.is_none()
            && matches!(
                Constructor.as_ref().or(paths.list.last()),
                Some(TypePath { qself: Some(_), path, .. })
                    if path.segments.last().is_some_and(|last| last.arguments.is_none())
            );
        if incomplete {
            Constructor = bare(&Type);
        }
        match Callee::new(&Type) {
            Some(Callee::Context(other)) => next = other.unraw(),
            Some(companion) => {
                if let Some(Constructor) = Constructor {
                    let (start, end) = around(paths.list.last());
                    paths.add(Constructor, start, end)?;
                }
                return Ok(companion.call(&paths, &body));
            }
            None => break,
        }
    }
    Err(Error::new_spanned(
        &name,
        format!(
            "cannot find the struct that `{name}` stands for, because this `#[refieldable] impl` \
            block does not define `{next}` as a struct or a type alias; specify `as Schema`"
        ),
    ))
}

pub fn construct(input: TokenStream) -> Result<TokenStream> {
    let construct = parse2::<ConstructInput>(input.clone())?;
    // The struct literal needs the attributes of the entries as well, for example for lints. So
    // `prepared!` gets the names of the entries that are left, and all entries in `input`.
    Ok(applied(
        construct
            .body
            .entries
            .iter()
            .map(|entry| &entry.field.attrs),
        (0..).map(|index| format_ident!("_{index}")),
        &quote! { prepared },
        &input,
    )
    .unwrap_or_else(|| construct.expand()))
}

/// Lets the compiler apply the attributes of `items`, such as `#[cfg(...)]`. `attrs` contains the
/// attributes of each item. See `Prepare`.
///
/// Returns a call of the macro `next!` of this crate, with a list of the items that are left, and
/// with `input`. Returns `None` if no item has an attribute.
fn applied<'a>(
    attrs: impl Iterator<Item = &'a Vec<Attribute>> + Clone,
    items: impl Iterator<Item = impl ToTokens>,
    next: &TokenStream,
    input: &TokenStream,
) -> Option<TokenStream> {
    let attr = attrs.clone().flatten().next()?;
    // The value of an entry can be a construction of the same struct, so the callback of each
    // construction has a different name.
    let callback = format_ident!(
        "__refield_{}",
        UniqueId::new(&Ident::new("callback", attr.span()), input),
        span = Span::mixed_site()
    );
    let items = attrs
        .zip(items)
        .map(|(attrs, item)| quote! { #(#attrs)* #item });
    let carrier = attributed(
        &qs! { Span::call_site() => #[derive($crate::Prepare)] #[$crate::discard] },
        &quote! { struct #callback(#(#items),*); },
    );
    Some(qs! { Span::call_site() =>
        {
            #carrier
            #callback! { #next #input }
        }
    })
}

/// Generates a construction from the entries that are left after the compiler has applied their
/// attributes.
pub fn prepared(input: TokenStream) -> Result<TokenStream> {
    let PreparedInput {
        left,
        mut construct,
    } = parse2(input)?;
    let mut names = (0..).map(|index| format_ident!("_{index}"));
    construct
        .body
        .entries
        .retain(|_| names.next().is_some_and(|name| left.contains(&name)));
    Ok(construct.expand())
}

pub fn companion(input: TokenStream) -> Result<TokenStream> {
    parse2::<Companion>(input).map(ToTokens::into_token_stream)
}

/// Defines the macro that calls another macro of this crate with what is left in a carrier.
pub fn prepare(input: TokenStream) -> Result<TokenStream> {
    let ItemStruct {
        ident: callback,
        fields,
        ..
    } = parse2(input)?;
    let left = fields.iter().map(|field| &field.ty);
    // The code of the user is an argument of the callback, and not a part of its definition. The
    // compiler parses what is inside of a `macro_rules!` in the edition of the macro and not in
    // that of the user, and many lints ignore it.
    Ok(quote! {
        macro_rules! #callback {
            ($next:ident $($request:tt)*) => {
                $crate::$next! { [#(#left),*], $($request)* }
            };
        }
    })
}

/// Reports a `#[refield(...)]` that configures nothing, and leaves the item as it is.
pub fn misplaced(item: TokenStream) -> TokenStream {
    let error = Error::new(
        Span::call_site(),
        "`refield` attributes belong to a struct or a type alias, below its `#[derive(Refield)]` or `#[refieldable]`",
    )
    .into_compile_error();
    quote! { #error #item }
}

#[cfg(test)]
mod tests;
