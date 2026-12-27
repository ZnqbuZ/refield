use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use std::collections::HashSet;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::token::Brace;
use syn::{
    Attribute, Error, Expr, FieldValue, Index, Member, Path, RangeLimits, Result, Token, Type,
    TypePath, Visibility, WhereClause, braced,
};

use super::field::{DefaultValue, FieldIr};
use super::utils::{UniqueId, is_place, lints, member_to_string, parse, qs};

/// The companion macro of a `#[derive(Refield)]` struct or of a
/// `#[refieldable] type` alias, which hands its schema to `construct!`.
///
/// Both carry the same schema; the only difference is which constructor the
/// direct (body-only) arm uses. An alias calls its target's `@__refield_alias`
/// arm at the alias definition site, which hands the schema to `companion!` to
/// generate an alias companion macro with its own identity.
pub(super) struct Companion {
    pub(super) vis: Visibility,
    pub(super) ident: Ident,
    pub(super) check: Ident,
    pub(super) schema: TokenStream,
}

impl Parse for Companion {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input =>
            (vis: Visibility),
            ident: Ident,
            check: Ident,
            [schema: TokenStream],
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
        let name = {
            let id = UniqueId::new(ident, &quote! { #ident #check });
            format_ident!(
                "__refield__{id}",
                span = Span::mixed_site().located_at(span)
            )
        };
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

/// The helper method generated on the target struct for a `default` expression.
pub(super) struct Helper<'f> {
    pub(super) attrs: &'f [Attribute],
    pub(super) vis: &'f Visibility,
    pub(super) ident: &'f Ident,
    pub(super) output: &'f Type,
    pub(super) where_clause: Option<&'f WhereClause>,
    pub(super) body: TokenStream,
    pub(super) konst: bool,
}

impl ToTokens for Helper<'_> {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            attrs,
            vis,
            ident,
            output,
            where_clause,
            body,
            konst,
        } = self;
        let lints = lints(attrs);
        let predicates = where_clause.iter().flat_map(|clause| &clause.predicates);
        let konst = konst.then(|| quote! { const });
        // The body is the user's expression, so only the lints of the
        // generated signature are allowed. Lints on the generated
        // name (`non_snake_case`, `dead_code`) never reach the user: the name
        // carries the macro's hygiene.
        tokens.extend(quote! {
            #[doc(hidden)]
            #[inline(always)]
            #(#lints)*
            #[allow(private_interfaces, private_bounds)]
            #vis #konst fn #ident(_: ::core::marker::PhantomData<Self>) -> #output
            where
                #(#predicates,)*
                (#output): ::core::marker::Sized,
            {
                #body
            }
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
        let content;
        let span = braced!(content in input).span.join();
        let body = content.parse()?;
        if !input.is_empty() {
            return Err(input.error("unexpected tokens after struct initialization body"));
        }
        Ok(Self {
            requested,
            r#as,
            span,
            body,
        })
    }
}

pub(super) struct ConstructBody {
    pub(super) entries: Vec<FieldValue>,
    /// The source, written either first as `source..` or last as `..source`.
    pub(super) source: Option<Expr>,
    /// Whether the source was written first. A source written first is read
    /// before the written fields; one written last is read after them.
    pub(super) front: bool,
}

impl ConstructBody {
    /// Parse a source written first, `source..`, if the next entry is one.
    ///
    /// No entry can be mistaken for it: one starts with attributes or a member,
    /// and neither parses as a range with a start and no end.
    fn source(input: ParseStream<'_>) -> Result<Option<Expr>> {
        let fork = input.fork();
        let front = fork.parse::<Expr>().is_ok_and(|expr| {
            matches!(
                expr,
                Expr::Range(range)
                    if range.attrs.is_empty()
                        && range.start.is_some()
                        && range.end.is_none()
                        && matches!(range.limits, RangeLimits::HalfOpen(_))
            )
        }) && (fork.is_empty() || fork.peek(Token![,]));
        if !front {
            return Ok(None);
        }
        let Expr::Range(range) = input.parse::<Expr>()? else {
            unreachable!("the fork has just parsed a range");
        };
        Ok(range.start.map(|start| *start))
    }
}

impl Parse for ConstructBody {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut source = Self::source(input)?;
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
            if let Some(source) = Self::source(input)? {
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

        // A value written last would have to be evaluated after the written
        // fields, yet bound before the automatic fields read it. Without
        // written fields, there is nothing to evaluate before it.
        if let Some(source) = source
            .as_ref()
            .filter(|source| !front && !entries.is_empty() && !is_place(source))
        {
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
    schema: Vec<FieldIr>,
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

        // Every helper method generated on the target struct takes the same
        // `PhantomData<Self>` argument. It is the first argument of the
        // identity check and of every helper call, which binds it to the
        // requested type, so a turbofish-free call still infers the struct's
        // generic arguments.
        let marker = format_ident!("__refield_marker", span = Span::mixed_site());
        let base = format_ident!("__refield_base", span = Span::mixed_site());
        let local = format_ident!("__refield_source", span = Span::mixed_site());

        // Where automatic fields read their values from. A place is read
        // directly per field; a value source is bound once below.
        let place = body.source.as_ref().is_some_and(is_place);
        // A read that fails (the source lacks the field, holds another type,
        // or is borrowed or moved) is an error in the source the user wrote,
        // so every read spans that source, from its first token to its last.
        // Only the location is borrowed: the tokens keep the macro's hygiene,
        // so they still count as generated code.
        let (open, close) = {
            let mut spans = body
                .source
                .to_token_stream()
                .into_iter()
                .map(|tree| tree.span());
            let first = spans.next().unwrap_or_else(Span::call_site);
            let last = spans.last().unwrap_or(first);
            (
                Span::mixed_site().located_at(first),
                Span::mixed_site().located_at(last),
            )
        };
        let source = body.source.as_ref().map(|source| {
            if place {
                source.to_token_stream()
            } else {
                let mut local = local.clone();
                local.set_span(open);
                quote! { #local }
            }
        });

        // The number of written schema fields, and every other field in the
        // schema's declaration order.
        let (written, automatic) = {
            let members = body
                .entries
                .iter()
                .map(|field| member_to_string(&field.member))
                .collect::<HashSet<_>>();
            let (written, automatic) = schema
                .iter()
                .partition::<Vec<_>, _>(|field| members.contains(&member_to_string(&field.target)));
            (written.len(), automatic)
        };
        // Whether an automatic field reads the source outside the
        // `#[allow(deprecated)]` of a deprecated target field.
        let reads = body.source.is_some() && automatic.iter().any(|field| !field.deprecated);

        // The value of a field that is not read from the source, if it declares
        // one.
        let default = |field: &FieldIr| match &field.default {
            DefaultValue::None => None,
            DefaultValue::Trait(span) => Some(qs! { *span => ::core::default::Default::default() }),
            DefaultValue::Helper(helper) => {
                Some(qs! { helper.span() => #requested::#helper(#marker) })
            }
        };

        // Each automatic field's initializer. Without a source it is the
        // default; a field that declares none gets none and stays missing.
        let fills = automatic
            .into_iter()
            .filter_map(|field| {
                let Some(source) = &source else {
                    return default(field).map(|default| (field, default));
                };
                let read = {
                    let mut member = field.target.clone();
                    match &mut member {
                        Member::Named(ident) => ident.set_span(close),
                        Member::Unnamed(index) => index.span = close,
                    }
                    let mut group = Group::new(Delimiter::Parenthesis, source.clone());
                    group.set_span(open);
                    let r#ref = field.r#ref.then(|| qs! { open => & });
                    qs! { close => #r#ref #group.#member }
                };
                Some((field, read))
            })
            .collect::<Vec<_>>();

        // Every schema field is either written or filled automatically. Only
        // then may the literal carry `..base`: a missing field must still be
        // reported by `rustc` as E0063 rather than read from the placeholder.
        let complete = written + fills.len() == schema.len();
        // `..base` ties the literal's type to the requested type (with every
        // generic argument) without wrapping the literal in a call, so the
        // literal stays an extending tail expression. `base` is only assigned
        // in dead code that never ends, so it is still unassigned in the
        // literal, which does not read it because every field is listed. A
        // `const fn` therefore needs no destructor for it. The identity method
        // is only defined on the type the schema was derived for, so a
        // mismatched `as Schema` is rejected even when both types have
        // identical fields.
        let update = complete.then(|| quote! { ..#base });

        // Each automatic field reads the source right in the literal. Whether
        // the target is deprecated is known from the schema: emitting
        // `#[allow(deprecated)]` unconditionally would turn a call inside a
        // `#[forbid(deprecated)]` scope into an E0453 hard error.
        let fills = fills.into_iter().map(|(field, fill)| {
            let target = &field.target;
            let allow = field.deprecated.then(|| quote! { #[allow(deprecated)] });
            qs! { target.span() =>
                #allow
                #target: #fill
            }
        });
        // Written fields stay untouched in the literal: attributes, spans,
        // parentheses, expected types, and temporary lifetime extension are
        // the ones of a native struct literal. Only `_`, which no literal
        // accepts, is replaced by the default that the field declares.
        let written = body.entries.iter().map(|field| {
            // Rust 2024 passes `_` through an `expr` fragment of a
            // `macro_rules!`, in an invisible group.
            let mut expr = &field.expr;
            while let Expr::Group(group) = expr {
                expr = &group.expr;
            }
            let Expr::Infer(placeholder) = expr else {
                return field.to_token_stream();
            };
            FieldValue {
                expr: Expr::Verbatim({
                    let name = member_to_string(&field.member);
                    match schema
                        .iter()
                        .find(|field| member_to_string(&field.target) == name)
                    {
                        Some(target) => default(target).unwrap_or_else(|| {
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
        let fills = if body.front {
            fills.chain(written).collect::<Vec<_>>()
        } else {
            written.chain(fills).collect::<Vec<_>>()
        };

        // A value source is evaluated exactly once, before every field. It is
        // bound even when no automatic field reads it, so whatever is left of
        // it is always dropped after the construction, at the end of the
        // expansion.
        let bind = body
            .source
            .as_ref()
            .filter(|_| !place)
            .map(|source| quote! { let #local = #source; });
        // A place that no automatic field reads is still touched, so it counts
        // as used; `let _ = place;` never moves or reads it. A place read only
        // under `#[allow(deprecated)]` is touched as well, so its own lints (a
        // deprecated static, say) are still reported.
        let touch = body
            .source
            .as_ref()
            .filter(|_| place && !reads)
            .map(|source| quote! { let _ = #source; });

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
                        #(#fills,)*
                        #update
                    }
                }
            }
        }
    }
}

impl Parse for ConstructInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input =>
            check: Ident,
            [schema: Vec<FieldIr>],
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
