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
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Error, Expr, Index, Item, Result, Stmt, Type, parse_quote, parse2};

use args::AliasArgs;
use call::{CallInput, Callee};
use common::{Errors, UniqueId, attributed, carried, carry, is_own, merge, qs, retain, turbofish};
use companion::Companion;
use construct::{ConstructInput, PreparedConstruct};
use context::Context;
use derive::DerivedStruct;
use schema::Schema;

/// The name of the attribute that configures the macros, as in `#[refield(default)]`.
const NAME: &str = "refield";

pub fn proc(args: TokenStream, input: TokenStream) -> TokenStream {
    let mut errors = Errors::default();
    let output = match parse2(input.clone()) {
        // If the arguments are invalid, the derive reports that, together with the errors in the
        // attributes of the fields.
        Ok(Item::Struct(_)) => attributed(
            &qs! { Span::call_site() => #[derive($crate::Refield)] },
            &quote! { #[refield(#args)] #input },
        ),
        Ok(Item::Type(mut alias)) => {
            // An alias has no derive, so the attributes are read and removed here.
            alias.attrs.insert(0, parse_quote! { #[refield(#args)] });
            let AliasArgs { r#as } = merge(&alias.attrs, &mut errors);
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
                        if errors.is_empty() {
                            errors.push(Error::new_spanned(
                                Type,
                                "`refieldable` type aliases must alias a struct or type alias path, \
                                or specify `#[refieldable(as = Schema)]`",
                            ));
                        }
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
            quote! { #alias #companion }
        }
        Ok(Item::Impl(item)) => {
            if !args.is_empty() {
                errors.push(Error::new_spanned(
                    &args,
                    "`refieldable` takes no arguments on `impl` blocks",
                ));
            }
            carry(&format_ident!("__RefieldCarrier"), &quote! { #item })
        }
        Ok(mut item) => {
            retain(&mut item, |attr| !is_own(attr));
            let mut bare = item.clone();
            retain(&mut bare, |_| false);
            errors.push(Error::new_spanned(
                bare,
                "`refieldable` can only be applied to structs, type aliases, or `impl` blocks",
            ));
            quote! { #item }
        }
        Err(error) => {
            errors.push(error);
            input
        }
    };
    let error = errors.finish_with(()).err().map(Error::into_compile_error);
    quote! { #output #error }
}

pub fn derive(input: TokenStream) -> Result<TokenStream> {
    let raw = input.clone();
    let input = parse2::<DeriveInput>(input)?;
    let Data::Struct(data) = &input.data else {
        return Err(Error::new(
            Span::call_site(),
            "`Refield` can only be derived for structs",
        ));
    };

    let check = format_ident!(
        "__refield_check__{}",
        UniqueId::new(&input.ident, &raw),
        span = Span::mixed_site()
    );
    let (schema, helpers) = Schema::extract(&data.fields, &input.attrs, &check)
        .unwrap_or_else(|error| Schema::invalid(&data.fields, &check, error));

    Ok(DerivedStruct {
        attrs: input.attrs,
        generics: input.generics,
        helpers,
        companion: Companion {
            vis: input.vis,
            ident: input.ident,
            check,
            schema,
        },
    }
    .into_token_stream())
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
    // `construct!` calls methods of the type, as in `Model::<u8>::method()`, where generic
    // arguments need the `::`. The struct literal is written with the schema, because
    // `<T as Trait>::Assoc { ... }` is unstable (E0658) and `T::Assoc { ... }` is ambiguous
    // (E0223). Whether both are the same type is checked with `Requested`.
    let (Requested, Constructor) = (turbofish(Requested), turbofish(Schema));
    let call = quote! { (#Requested), (#Constructor), #body };
    Ok(match callee {
        Callee::Companion(path) => quote! { #path! { @__refield_call #call } },
        // If there is no annotated block, the compiler reports that it cannot find the macro.
        // That is why the name of the macro says what is missing.
        Callee::Context(name) => qs! { name.span() =>
            __refield_self_requires_a_refieldable_impl! { #name #call }
        },
    })
}

pub fn construct(input: TokenStream) -> Result<TokenStream> {
    let construct = parse2::<ConstructInput>(input.clone())?;
    let Some(attr) = construct
        .body
        .entries
        .iter()
        .find_map(|entry| entry.field.attrs.first())
    else {
        return Ok(construct.expand());
    };

    // Only the compiler knows which entries a `#[cfg(...)]` disables. So this outputs a carrier
    // with a field for every entry, which has the attributes of the entry, and its index as the
    // name. For the fields that are left, `Prepare` defines the macro `callback`, which calls
    // `prepared!` with their indices and with `input`. The entries in `input` still have their
    // attributes, since the struct literal needs them.
    //
    // The value of an entry can be a construction of the same struct, so the callback of each
    // construction has a different name.
    let callback = format_ident!(
        "__refield_{}",
        UniqueId::new(&Ident::new("callback", attr.span()), &input),
        span = Span::mixed_site()
    );
    let entries = construct
        .body
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let attrs = &entry.field.attrs;
            let index = Index::from(index);
            quote! { #(#attrs)* #index: () }
        });
    let carrier = carry(&callback, &quote! { __RefieldEntries { #(#entries),* }; });
    Ok(qs! { Span::call_site() =>
        {
            #carrier
            #callback! { #input }
        }
    })
}

/// Generates a construction from the entries that are left after the compiler has applied their
/// attributes.
pub fn prepared(input: TokenStream) -> Result<TokenStream> {
    let PreparedConstruct {
        left,
        mut construct,
    } = parse2(input)?;
    let mut indices = (0..).map(Index::from);
    construct
        .body
        .entries
        .retain(|_| indices.next().is_some_and(|index| left.contains(&index)));
    Ok(construct.expand())
}

pub fn companion(input: TokenStream) -> Result<TokenStream> {
    parse2::<Companion>(input).map(ToTokens::into_token_stream)
}

/// Generates what the code in a carrier is there for, after the compiler has applied the
/// attributes in it: the callback of a construction, or an `impl` block with `#[refieldable]`.
pub fn prepare(input: TokenStream) -> Result<TokenStream> {
    match carried(parse2(input)?) {
        // The code of the user is an argument of the callback, and not a part of its
        // definition. The compiler parses what is inside of a `macro_rules!` in the edition of
        // the macro and not in that of the user, and many lints ignore it.
        Some((callback, Stmt::Expr(Expr::Struct(entries), _))) => {
            let left = entries.fields.iter().map(|entry| &entry.member);
            Ok(quote! {
                macro_rules! #callback {
                    ($($request:tt)*) => {
                        $crate::prepared! { [#(#left),*], $($request)* }
                    };
                }
            })
        }
        Some((_, Stmt::Item(Item::Impl(item)))) => {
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
            let context = Context::new(&item);
            Ok(quote! {
                const _: () = {
                    #misplaced
                    use __refield_misplaced as refield;
                    #context
                    #item
                };
            })
        }
        _ => unreachable!("only `carry` writes a carrier"),
    }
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
