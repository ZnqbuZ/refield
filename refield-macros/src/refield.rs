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
    Attribute, Data, DeriveInput, Error, Expr, Index, Item, Result, Stmt, Type, TypePath,
    parse_quote, parse2,
};

use args::AliasArgs;
use call::CallInput;
use common::{
    Errors, UniqueId, associated, attributed, bare, carried, carry, is_own, is_self, qs, read,
    retain, turbofish,
};
use companion::Companion;
use construct::{ConstructInput, PreparedConstruct};
use context::Context;
use derive::DerivedStruct;
use schema::{Schema, nominal, resolve};

/// The name of the attribute that configures the macros, as in `#[refield(default)]`.
const NAME: &str = "refield";

pub fn proc(args: TokenStream, input: TokenStream) -> TokenStream {
    let mut errors = Errors::default();
    let output = match parse2(input.clone()) {
        Ok(Item::Struct(mut item)) => {
            if !args.is_empty() {
                item.attrs.push(parse_quote! { #[refield(#args)] });
            }
            // If the arguments are invalid, the derive reports that, together with the errors
            // in the attributes of the fields.
            attributed(
                &qs! { Span::call_site() => #[derive($crate::Refield)] },
                &quote! { #item },
            )
        }
        Ok(Item::Type(alias)) => {
            let AliasArgs { r#as } = read(args, &mut errors);
            // `as = Self` is an error here already, and not only where the alias is
            // constructed. The generic arguments in `as = Target<u32>` are not needed: the
            // struct literal is written with the alias, and a macro has none.
            let Target = r#as
                .and_then(|path| errors.handle(resolve(&path)))
                .or_else(|| nominal(&alias.ty));
            // If there was an error in the arguments, the target may be missing because of it.
            if Target.is_none() && errors.is_empty() {
                errors.push(Error::new_spanned(
                    &alias.ty,
                    "`refieldable` type aliases must alias a struct or type alias path, \
                    or specify `#[refieldable(as = Schema)]`",
                ));
            }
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
            let mut item = Item::Type(alias);
            retain(&mut item, |attr| {
                if is_own(attr) {
                    errors.push(Error::new_spanned(
                        attr,
                        "`refield` attributes are not supported on type aliases; pass arguments to `#[refieldable(...)]`",
                    ));
                }
                !is_own(attr)
            });
            quote! { #item #companion }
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
    let (schema, helpers) =
        Schema::extract(&data.fields, &input.attrs, &check).unwrap_or_else(|error| {
            // Generates a method with the error in its return type, and lets every construction
            // take the values of the fields from this method. The compiler reports the error in
            // the method. It reports nothing more about the constructions, because it does not
            // check a value whose type contains an error.
            let invalid = format_ident!("{check}_invalid", span = Span::mixed_site());
            let error = error.into_compile_error();
            (
                Schema::invalid(&data.fields, &invalid),
                vec![quote! {
                    #[doc(hidden)]
                    pub const fn #invalid(
                        _: ::core::marker::PhantomData<Self>,
                    ) -> [(); { #error 0 }] {
                        loop {}
                    }
                }],
            )
        });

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
        r#as,
        body,
    } = parse2(input)?;

    // `construct!` calls methods of the type, as in `Model::<u8>::method()`, where generic
    // arguments need the `::`.
    let Requested = turbofish(Requested);

    let (Target, Constructor) = match r#as {
        // The struct literal is written with the schema, because `<T as Trait>::Assoc { ... }`
        // is unstable (E0658) and `T::Assoc { ... }` is ambiguous (E0223). Whether both are the
        // same type is checked with `Requested`.
        Some(path) => (resolve(&path)?, path),
        // `Self` does not say which struct it is. But `#[refieldable]` on an `impl` block
        // defines a macro next to the block that knows, so the construction is passed on to
        // this macro. If there is no such block, the compiler reports that it cannot find the
        // macro. That is why the name of the macro says what is missing.
        None => {
            let segments = &Requested.path.segments;
            // What the macro is asked for: `@self`, or `@assoc` for the associated type in
            // `Self::Assoc`, `Self::Assoc::<Args>`, or `<Self as Trait>::Assoc`. The macro knows
            // the associated types of the block by their names. `Trait` is not compared with
            // the trait of the block, because it may be imported under another name. If it
            // really is another trait, the macro may use the schema of the wrong struct. That
            // is an error, because `Requested` does not have the method that identifies this
            // struct.
            if let Some((arm, segment)) = match &Requested.qself {
                None if is_self(&Requested.path) => Some((quote! { @self }, &segments[0])),
                None => (segments.len() == 2
                    && segments[0].ident == "Self"
                    && segments[0].arguments.is_none())
                .then(|| (quote! { @assoc }, &segments[1])),
                Some(qself) => match &*qself.ty {
                    Type::Path(Type) => (Type.qself.is_none()
                        && Type.path.is_ident("Self")
                        && qself.position >= 1
                        && segments.len() == qself.position + 1)
                        .then(|| (quote! { @assoc }, &segments[qself.position])),
                    _ => None,
                },
            } {
                let name = segment.ident.unraw();
                return Ok(qs! { name.span() =>
                    __refield_self_requires_a_refieldable_impl! {
                        #arm
                        #name,
                        (#Requested),
                        #body
                    }
                });
            }
            if Requested.qself.is_some() || associated(&Requested.path).is_some() {
                return Err(Error::new_spanned(
                    Requested,
                    "associated types require an explicit schema `refield!(<Type as Trait>::Assoc as Schema { ... })` or an enclosing `#[refieldable] impl` block",
                ));
            }
            (bare(&Requested.path), Requested.path.clone())
        }
    };

    // The path of the struct literal, which is an expression as well.
    let Constructor = turbofish(TypePath {
        attrs: Vec::new(),
        qself: None,
        path: Constructor,
    });

    Ok(quote! {
        #Target! {
            @__refield_call
            (#Requested),
            (#Constructor),
            #body
        }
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
        Some((_, Stmt::Item(Item::Impl(mut item)))) => {
            // `#[refield(...)]` has no meaning in an `impl` block, so it is reported and
            // removed. The block and the constructions in it then compile, and cause no more
            // errors. The compiler would reject the attribute as well, but it suggests a
            // missing `derive` instead of `#[refieldable(...)]`.
            let mut errors = Errors::default();
            let mut reject = |attr: &Attribute, place| {
                if is_own(attr) {
                    errors.push(Error::new_spanned(
                        attr,
                        format!("`refield` attributes are not supported {place}"),
                    ));
                }
                !is_own(attr)
            };
            item.attrs.retain(|attr| reject(attr, "on `impl` blocks"));
            let mut block = Item::Impl(item.clone());
            retain(&mut block, |attr| reject(attr, "inside an `impl` block"));

            let context = Context::new(&item);
            if context.Target.is_none() && context.assoc.is_empty() {
                errors.push(Error::new_spanned(
                    &item.self_ty,
                    "`refieldable` `impl` blocks require a nominal target `Self` type \
                    or associated type definitions with nominal paths",
                ));
            }

            let error = errors.finish_with(()).err().map(Error::into_compile_error);
            Ok(quote! {
                #error
                const _: () = {
                    #context
                    #block
                };
            })
        }
        _ => unreachable!("only `carry` writes a carrier"),
    }
}

#[cfg(test)]
mod tests;
