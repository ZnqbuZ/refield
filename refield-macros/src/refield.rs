mod args;
mod common;
mod construct;
mod context;
mod extract;
mod schema;

use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{
    Data, DeriveInput, Error, Expr, ImplItem, Index, Item, Result, Stmt, Type, TypePath,
    parse_quote, parse2,
};

use args::AliasArgs;
use common::{
    Errors, UniqueId, associated, attributed, bare, carried, carry, is_own, is_self, qs, read,
    retain, turbofish,
};
use construct::{CallInput, ConstructInput, PreparedConstruct};
use context::Context;
use extract::{Companion, DerivedStruct};
use schema::{Schema, concrete, nominal};

/// The attribute that configures the macros.
const NAME: &str = "refield";

pub fn proc(args: TokenStream, input: TokenStream) -> TokenStream {
    let mut errors = Errors::default();
    let output = match parse2(input.clone()) {
        Ok(Item::Struct(mut item)) => {
            if !args.is_empty() {
                item.attrs.push(parse_quote! { #[refield(#args)] });
            }
            // The derive reports what is invalid, together with the fields.
            attributed(
                &qs! { Span::call_site() => #[derive($crate::Refield)] },
                &quote! { #item },
            )
        }
        Ok(Item::Type(alias)) => {
            let AliasArgs { r#as } = read(args, &mut errors);
            // `as = Self` / `as = Type::<T>::Assoc` / `as = Target<u32>` are
            // validated here, at the alias definition site. Only the bare path is
            // kept: it names the companion macro, while a literal is written with
            // the alias itself.
            let target = r#as
                .and_then(|path| errors.handle(concrete(&path).map(bare)))
                .or_else(|| nominal(&alias.ty));
            // An invalid argument may be the one that names the target.
            if target.is_none() && errors.is_empty() {
                errors.push(Error::new_spanned(
                    &alias.ty,
                    "`refieldable` type aliases must alias a struct or type alias path, \
                    or specify `#[refieldable(as = Schema)]`",
                ));
            }
            // Ask the target's companion macro for its schema *at the alias
            // definition site*, so every path in the schema resolves where the alias
            // was written. The target then calls `companion!`, which
            // generates an independent companion macro for the alias itself.
            let companion = target.map(|target| {
                let (vis, ident) = (&alias.vis, &alias.ident);
                quote! {
                    #target! {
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
            carry(&format_ident!("__Carrier"), &quote! { #item })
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
            // The type of the method that every field comes from contains the error.
            // `rustc` reports an error where it is, and nothing that follows from the
            // type of a value with one.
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
        requested,
        r#as,
        span,
        body,
    } = parse2(input)?;

    // Every deferred-context arm forwards the caller's full request (with
    // generic arguments) plus the untouched body tokens.
    let requested = turbofish(requested);
    let body = {
        let mut body = Group::new(Delimiter::Brace, body);
        body.set_span(span);
        body
    };

    let (target, constructor) = match r#as {
        // A qualified path (`<Ty as Trait>::Assoc`) is rejected in
        // struct-expression position on stable Rust (E0658), and a `Ty::Assoc`
        // head is ambiguous (E0223). The explicit schema names the same type,
        // so it is used for the literal; `requested` keeps the caller's path
        // (and its generic arguments) for the schema identity check.
        //
        // The companion macro itself is named by the bare path; only the
        // literal keeps the generic arguments.
        Some(path) => (bare(concrete(&path)?), path),
        // Without an explicit schema, `Self` and the associated types of
        // `Self` are resolved by the enclosing `#[refieldable] impl` context,
        // if any. The request is emitted as a call to an unqualified macro
        // that is defined lexically inside such an `impl` block. Anywhere else,
        // `rustc` reports the macro as missing, so its name is the diagnostic.
        None => {
            let segments = &requested.path.segments;
            // `Self::Assoc`, `Self::Assoc::<Args>`, and `<Self as Trait>::Assoc`
            // name the same candidate and share one forwarding: the trait is
            // not matched by name here. The candidate schema of the enclosing
            // `impl` block is validated at compile time by the schema identity
            // check on the *requested* type, so a renamed trait import resolves
            // exactly like the written one, while `<Self as OtherTrait>::Assoc`
            // is rejected unless its schema is named explicitly.
            if let Some(assoc) = match &requested.qself {
                None => (segments.len() == 2
                    && segments[0].ident == "Self"
                    && segments[0].arguments.is_none())
                .then(|| &segments[1]),
                Some(qself) => match &*qself.ty {
                    Type::Path(ty) => (ty.qself.is_none()
                        && ty.path.is_ident("Self")
                        && qself.position >= 1
                        && segments.len() == qself.position + 1)
                        .then(|| &segments[qself.position]),
                    _ => None,
                },
            } {
                let key = assoc.ident.unraw();
                return Ok(qs! { key.span() =>
                    __refield_self_requires_a_refieldable_impl! {
                        @assoc
                        #key,
                        (#requested),
                        #body
                    }
                });
            }
            if requested.qself.is_some() || associated(&requested.path).is_some() {
                return Err(Error::new_spanned(
                    requested,
                    "associated types require an explicit schema `refield!(<Type as Trait>::Assoc as Schema { ... })` or an enclosing `#[refieldable] impl` block",
                ));
            }
            if is_self(&requested.path) {
                let ident = &segments[0].ident;
                return Ok(qs! { ident.span() =>
                    __refield_self_requires_a_refieldable_impl! {
                        @self
                        #ident,
                        (#requested),
                        #body
                    }
                });
            }
            (bare(&requested.path), requested.path.clone())
        }
    };

    // The requested type keeps every generic argument and qualifier: the
    // schema identity check runs on it. The literal is written with the explicit
    // schema instead, if there is one: the requested type may not name a struct.
    let constructor = turbofish(TypePath {
        attrs: Vec::new(),
        qself: None,
        path: constructor,
    });

    Ok(quote! {
        #target! {
            @__refield_call
            (#requested),
            (#constructor),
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
        .find_map(|entry| entry.attrs.first())
    else {
        return Ok(construct.expand());
    };

    // The attributes decide which entries there are, and only `rustc` can say what a
    // `cfg` means. So the carrier holds the attributes of each entry on a field with its
    // index. `prepare` tells `prepared!` which ones `rustc` leaves, and the attributes of
    // these go on into the literal, untouched.
    //
    // The value of an entry may construct the same struct again, so the callback is named
    // after the request.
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
            let attrs = &entry.attrs;
            let index = Index::from(index);
            quote! { #(#attrs)* #index: () }
        });
    let carrier = carry(&callback, &quote! { __Entries { #(#entries),* }; });
    Ok(qs! { Span::call_site() =>
        {
            #carrier
            #callback! { #input }
        }
    })
}

/// Expand a construction with the entries that `rustc` left of it.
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

/// Expand what a carrier is for once `rustc` has processed the attributes in it: a
/// construction with attributed entries, or a `#[refieldable] impl` block.
pub fn prepare(input: &TokenStream) -> Result<TokenStream> {
    match carried(parse2(input.clone())?) {
        // Nothing that the user wrote is a part of the callback, which only passes the
        // request on: what is in a `macro_rules!` follows the edition of that instead of
        // the user's, and many lints ignore it.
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
            let mut errors = Errors::default();
            for attr in item.attrs.iter().filter(|attr| is_own(attr)) {
                errors.push(Error::new_spanned(
                    attr,
                    "`refield` attributes are not supported on `impl` blocks",
                ));
            }
            for item in &item.items {
                let attrs = match item {
                    ImplItem::Const(item) => &item.attrs,
                    ImplItem::Fn(item) => &item.attrs,
                    ImplItem::Type(item) => &item.attrs,
                    ImplItem::Macro(item) => &item.attrs,
                    _ => continue,
                };
                for attr in attrs.iter().filter(|attr| is_own(attr)) {
                    errors.push(Error::new_spanned(
                        attr,
                        "`refield` attributes are not supported on items inside an `impl` block",
                    ));
                }
            }
            errors.finish_with(())?;

            let context = Context::new(&item);
            if context.target.is_none() && context.assoc.is_empty() {
                return Err(Error::new_spanned(
                    &item.self_ty,
                    "`refieldable` `impl` blocks require a nominal target `Self` type \
                    or associated type definitions with nominal paths",
                ));
            }

            Ok(quote! {
                const _: () = {
                    #context
                    #item
                };
            })
        }
        _ => unreachable!("only `carry` writes a carrier"),
    }
}

/// The `impl` block in a carrier that [`prepare`] rejects, without the attributes
/// that `rustc` would report once more.
pub fn recover(input: &TokenStream) -> TokenStream {
    match parse2(input.clone()).ok().and_then(carried) {
        Some((_, Stmt::Item(mut item))) => {
            retain(&mut item, |attr| !is_own(attr));
            item.into_token_stream()
        }
        _ => TokenStream::new(),
    }
}

#[cfg(test)]
mod tests;
