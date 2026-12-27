use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use std::collections::HashSet;
use syn::parse::discouraged::Speculative;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::token::Brace;
use syn::{
    Attribute, Error, Expr, ExprRange, FieldValue, Generics, Index, Member, Path, RangeLimits,
    Result, Token, TypePath, Visibility, braced,
};

use super::field::{DefaultValue, FieldIr, Schema};
use super::utils::{ToStringExt, UniqueId, is_place, lints, parse, qs};

/// The companion macro of a `#[derive(Refield)]` struct or of a
/// `#[refieldable] type` alias, which hands its [`Schema`] to `construct!`.
///
/// Both carry the same schema; the only difference is which constructor the
/// direct (body-only) arm uses. An alias calls its target's `@__refield_alias`
/// arm at the alias definition site, which hands the schema to `companion!` to
/// generate an alias companion macro with its own identity.
pub(super) struct Companion {
    pub(super) vis: Visibility,
    pub(super) ident: Ident,
    pub(super) check: Ident,
    pub(super) schema: Schema,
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

        // `$vis use` cannot reexport a macro from the crate unless it is exported.
        let export = matches!(vis, Visibility::Public(_)).then(|| {
            quote! {
                #[allow(non_local_definitions)]
                #[macro_export]
            }
        });
        // These determine all of the arms, and the name of `check` already covers
        // every token of the struct with its position.
        let name = format_ident!(
            "__refield__{}",
            UniqueId::new(ident, &quote! { #ident #check }),
            span = Span::mixed_site().located_at(span)
        );
        let arms = {
            // Every constructing arm hands `construct!` the same schema. They only
            // differ in the requested type and the path of the literal.
            let construct = |requested: &dyn ToTokens, constructor: &dyn ToTokens| {
                qs! { span =>
                    $crate::construct! {
                        #check,
                        [ #schema ],
                        (#requested),
                        (#constructor),
                        { $($body)* }
                    }
                }
            };
            let call = construct(
                &qs! { span => $($requested)+ },
                &qs! { span => $($constructor)+ },
            );
            let direct = construct(ident, ident);

            qs! { span =>
                (@__refield_call ($($requested:tt)+), ($($constructor:tt)+), { $($body:tt)* }) => {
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

/// What is generated for a struct: the identity method, the field helpers, and
/// the companion macro.
///
/// The methods live on the struct itself, so custom defaults evaluate in the
/// definition site's generic scope and can reach private items. Every schema
/// name maps to exactly one identity method, so `construct!` can require that
/// the constructed value belongs to the requested type before returning it.
pub(super) struct DerivedStruct {
    pub(super) attrs: Vec<Attribute>,
    pub(super) generics: Generics,
    pub(super) helpers: Vec<TokenStream>,
    pub(super) companion: Companion,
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
        // As in the output of the built-in derives, naming a deprecated struct
        // here is no use of it.
        let target = {
            let mut ident = ident.clone();
            ident.set_span(Span::call_site().located_at(ident.span()));
            ident
        };
        // `construct!` passes the same `PhantomData<Self>` marker to the
        // identity check and to every helper call, so they all infer the same
        // generic arguments. The value is only named in dead code, where its
        // type becomes the type of the literal.
        tokens.extend(quote! {
            #[automatically_derived]
            #(#lints)*
            impl #impl_generics #target #type_generics #where_clause {
                #[doc(hidden)]
                #[inline(always)]
                #[allow(private_interfaces, private_bounds)]
                pub const fn #check(_: ::core::marker::PhantomData<Self>) -> Self
                where
                    Self: ::core::marker::Sized,
                {
                    ::core::panic!("refield: internal placeholder evaluated")
                }
                #(#helpers)*
            }
            #companion
        });
    }
}

/// A `refield!(Requested as Schema { ... })` request.
pub(super) struct CallInput {
    pub(super) requested: TypePath,
    /// The schema written after `as`, if any.
    pub(super) r#as: Option<Path>,
    /// The span of the body's braces.
    pub(super) span: Span,
    pub(super) body: TokenStream,
}

impl Parse for CallInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let requested = input.parse()?;
        let r#as = if input.peek(Token![as]) {
            input.parse::<Token![as]>()?;
            Some(input.parse()?)
        } else {
            None
        };
        if !input.peek(Brace) {
            return Err(input.error("expected `{` after type path"));
        }
        // `braced!` looks through the invisible group around a body that a
        // `macro_rules!` passes on as a fragment.
        let content;
        let span = braced!(content in input).span.join();
        if !input.is_empty() {
            return Err(input.error("unexpected tokens after struct initialization body"));
        }
        Ok(Self {
            requested,
            r#as,
            span,
            body: content.parse()?,
        })
    }
}

pub(super) struct ConstructBody {
    pub(super) entries: Vec<FieldValue>,
    /// The source, written either first as `source..` or last as `..source`.
    pub(super) source: Option<Expr>,
    /// Whether the source is read before the written fields: it was written
    /// first, or no field was written at all. What `cfg` leaves of the entries
    /// does not matter.
    pub(super) front: bool,
}

impl ConstructBody {
    /// Parse a source written first, `source..`, if the next entry is one.
    ///
    /// No entry can be mistaken for it: one starts with attributes or a member,
    /// and neither parses as a range with a start and no end.
    fn source(input: ParseStream<'_>) -> Option<Expr> {
        let fork = input.fork();
        let Ok(Expr::Range(ExprRange {
            start: Some(start),
            limits: RangeLimits::HalfOpen(_),
            end: None,
            ..
        })) = fork.parse()
        else {
            return None;
        };
        if !fork.is_empty() && !fork.peek(Token![,]) {
            return None;
        }
        input.advance_to(&fork);
        Some(*start)
    }
}

impl Parse for ConstructBody {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut source = Self::source(input);
        let front = source.is_some();
        if front && !input.is_empty() {
            input.parse::<Token![,]>()?;
        }

        let mut entries = Vec::new();
        while !input.is_empty() {
            if input.peek(Token![..]) {
                let dots = input.parse::<Token![..]>()?;
                if front {
                    return Err(Error::new_spanned(
                        dots,
                        "the source is already written first as `source..`",
                    ));
                }
                source = Some(input.parse()?);
                if !input.is_empty() {
                    return Err(input.error("cannot have a comma or fields after `..`"));
                }
                break;
            }
            if let Some(source) = Self::source(input) {
                return Err(Error::new_spanned(
                    source,
                    "`source..` must be the first entry in the body",
                ));
            }
            entries.push(input.parse()?);
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }

        // Without written fields, there is nothing to evaluate before the source.
        let front = front || entries.is_empty();
        // A value written last would have to be evaluated after the written
        // fields, yet bound before the automatic fields read it.
        if let Some(source) = source.as_ref().filter(|source| !front && !is_place(source)) {
            return Err(Error::new_spanned(
                source,
                "a value source cannot follow written fields; write it first as `source..`, or bind it to a local and spread the local",
            ));
        }
        Ok(Self {
            entries,
            source,
            front,
        })
    }
}

/// A `construct!` request, and the expression it expands to.
pub(super) struct ConstructInput {
    check: Ident,
    schema: Schema,
    requested: TokenStream,
    constructor: TokenStream,
    pub(super) body: ConstructBody,
}

impl ConstructInput {
    /// Render the final construction expression.
    ///
    /// The entries are the ones that `rustc` keeps, whatever attributes they have, so the
    /// automatic fields are excluded by member alone.
    pub(super) fn expand(&self) -> TokenStream {
        let Self {
            check,
            schema,
            requested,
            constructor,
            body,
        } = self;

        // Every method generated on the target struct takes a
        // `PhantomData<Self>`. The identity check binds this one to the
        // requested type, so the helper calls that share it infer the struct's
        // generic arguments without a turbofish.
        let marker = format_ident!("__refield_marker", span = Span::mixed_site());
        let base = format_ident!("__refield_base", span = Span::mixed_site());

        // The schema's fields that are not written, in the schema's declaration
        // order.
        let automatic = {
            let written = body
                .entries
                .iter()
                .map(|entry| entry.member.to_string())
                .collect::<HashSet<_>>();
            schema
                .fields
                .iter()
                .filter(|field| !written.contains(&field.target.to_string()))
                .collect::<Vec<_>>()
        };

        // What the construction does with its source: it touches a place, or
        // binds a value, in front of the literal. Each automatic field reads the
        // place or the local, in parentheses, up to `close`.
        let (touch, bind, source) = match &body.source {
            None => (None, None, None),
            Some(source) => {
                // A read that fails (the source lacks the field, holds another
                // type, or is borrowed or moved) is an error in the source the
                // user wrote, so every read spans that source, from its first token
                // to its last. Only the location is borrowed: the tokens keep the
                // macro's hygiene, so they still count as generated code.
                let (open, close) = {
                    let mut spans = source.to_token_stream().into_iter().map(|tree| tree.span());
                    let first = spans.next().unwrap_or_else(Span::call_site);
                    let mixed = Span::mixed_site();
                    (
                        mixed.located_at(first),
                        mixed.located_at(spans.last().unwrap_or(first)),
                    )
                };
                let parens = |tokens| {
                    let mut group = Group::new(Delimiter::Parenthesis, tokens);
                    group.set_span(open);
                    group
                };
                if is_place(source) {
                    // Read in place, so that fields can be moved out of it one by
                    // one. A place that no automatic field reads is still touched,
                    // so it counts as used; `let _ = place;` never moves or reads
                    // it. A place read only under `#[allow(deprecated)]` is touched
                    // as well, so its own lints (a deprecated static, say) are
                    // still reported.
                    let place = parens(source.to_token_stream());
                    let reads = automatic.iter().any(|field| !field.deprecated);
                    let touch = (!reads).then(|| quote! { let _ = #place; });
                    (touch, None, Some((place, close)))
                } else {
                    // Bound even when no automatic field reads it, so it is
                    // evaluated exactly once, before every field, and whatever is
                    // left of it is always dropped after the construction, at the
                    // end of the expansion.
                    let local = format_ident!("__refield_source", span = open);
                    (
                        None,
                        Some(quote! { let #local = #source; }),
                        Some((parens(local.into_token_stream()), close)),
                    )
                }
            }
        };

        // The initializer of each automatic field. A field that has neither a
        // source nor a default has none and stays missing.
        let fills = automatic
            .iter()
            .map(|field| {
                // Whether the target is deprecated is known from the schema:
                // emitting `#[allow(deprecated)]` unconditionally would turn a
                // call inside a `#[forbid(deprecated)]` scope into an E0453
                // hard error.
                let allow = field.deprecated.then(|| quote! { #[allow(deprecated)] });
                let target = &field.target;
                let fill = match &source {
                    None => self.default(field, &marker)?,
                    Some((source, close)) => {
                        let r#ref = field.r#ref.then(|| qs! { source.span() => & });
                        let mut member = target.clone();
                        match &mut member {
                            Member::Named(ident) => ident.set_span(*close),
                            Member::Unnamed(index) => index.span = *close,
                        }
                        qs! { *close => #r#ref #source.#member }
                    }
                };
                Some(qs! { target.span() =>
                    #allow
                    #target: #fill
                })
            })
            .collect::<Vec<_>>();

        // Written fields stay untouched in the literal: attributes, spans,
        // parentheses, expected types, and temporary lifetime extension are
        // the ones of a native struct literal. Only `_`, which no literal
        // accepts, is replaced by the default that the field declares.
        let written = body.entries.iter().map(|field| {
            // An `expr` fragment of a `macro_rules!` arrives in an invisible
            // group.
            let mut expr = &field.expr;
            while let Expr::Group(group) = expr {
                expr = &group.expr;
            }
            let Expr::Infer(placeholder) = expr else {
                return field.to_token_stream();
            };
            FieldValue {
                expr: Expr::Verbatim({
                    let name = field.member.to_string();
                    match schema
                        .fields
                        .iter()
                        .find(|field| field.target.to_string() == name)
                    {
                        Some(target) => self.default(target, &marker).unwrap_or_else(|| {
                            let message = format!(
                                "`{name}` declares no default for `_` to take; \
                                add `#[refield(default)]` to the field, or write a value"
                            );
                            qs! { placeholder.span() => ::core::compile_error!(#message) }
                        }),
                        // `rustc` reports the unknown field.
                        None => qs! { placeholder.span() => () },
                    }
                }),
                ..field.clone()
            }
            .into_token_stream()
        });
        // Fields are evaluated in literal order, so a source written first is
        // read before the written fields and a place written last after them.
        let fields = {
            let fills = fills.iter().flatten().cloned();
            if body.front {
                fills.chain(written).collect::<Vec<_>>()
            } else {
                written.chain(fills).collect::<Vec<_>>()
            }
        };

        // `..base` ties the literal's type to the requested type (with every
        // generic argument) without wrapping the literal in a call, so the
        // literal stays an extending tail expression. `base` is only assigned
        // in dead code that never ends, so it is still unassigned in the
        // literal, which does not read it because every field is listed. A
        // `const fn` therefore needs no destructor for it. The identity method
        // is only defined on the type the schema was derived for, so a
        // mismatched `as Schema` is rejected even when both types have
        // identical fields.
        //
        // Only when every automatic field has a value may the literal carry
        // `..base`: a missing field must still be reported by `rustc` as E0063
        // rather than read from the placeholder.
        let update = fills
            .iter()
            .all(Option::is_some)
            .then(|| quote! { ..#base });
        // How long the temporaries in the tail of a block live depends on the edition of
        // its braces. In these ones of a Rust 2021 crate, they live to the end of the
        // caller's statement, as they do in a plain struct literal in every edition.
        //
        // The `..base` in the tail always triggers the lint. The statements evaluate the
        // user's source, so they keep every lint that the caller enables.
        qs! { Span::call_site() =>
            {
                let #marker = ::core::marker::PhantomData;
                let #base;
                if false {
                    #base = #requested::#check(#marker);
                    loop {}
                }
                #bind
                #touch
                #[allow(clippy::needless_update)]
                {
                    #constructor {
                        #(#fields,)*
                        #update
                    }
                }
            }
        }
    }

    /// The default that `field` declares.
    fn default(&self, field: &FieldIr, marker: &Ident) -> Option<TokenStream> {
        let requested = &self.requested;
        Some(match field.default.as_ref()? {
            DefaultValue::Trait(span) => qs! { *span => ::core::default::Default::default() },
            DefaultValue::Helper(helper) => qs! { helper.span() => #requested::#helper(#marker) },
        })
    }
}

impl Parse for ConstructInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input =>
            check: Ident,
            [schema: Schema],
            (requested: TokenStream),
            (constructor: TokenStream),
            {body: ConstructBody},
        )
    }
}

/// The indices of the entries that `rustc` left, and the request that `construct!`
/// received.
pub(super) struct PreparedConstruct {
    pub(super) left: Vec<Index>,
    pub(super) construct: ConstructInput,
}

impl Parse for PreparedConstruct {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input => [left: Vec<Index>], construct: ConstructInput)
    }
}
