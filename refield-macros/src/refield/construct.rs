use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote};
use std::collections::HashSet;
use syn::parse::discouraged::Speculative;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::token::Brace;
use syn::{
    Error, Expr, ExprRange, FieldValue, Index, Member, Path, RangeLimits, Result, Token, TypePath,
    parse2,
};

use super::common::{Errors, ToStringExt, is_name, parse, qs, ungroup};
use super::entry::Entry;
use super::schema::{DefaultValue, FieldIr, Schema};

/// A `refield!(Requested as Schema { ... })` request.
pub struct CallInput {
    pub requested: TypePath,
    /// The schema written after `as`, if any.
    pub r#as: Option<Path>,
    /// The body in its braces, as it was written. If they were built anew, `rustc` would
    /// ignore the invisible groups around the fragments in them.
    pub body: TokenTree,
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
        // A body that a `macro_rules!` passes on as a fragment is in an invisible group,
        // which `peek` looks through.
        let mut body = input.parse()?;
        loop {
            match &body {
                TokenTree::Group(group) if group.delimiter() == Delimiter::None => {
                    body = parse2(group.stream())?;
                }
                _ => break,
            }
        }
        if !input.is_empty() {
            return Err(input.error("unexpected tokens after struct initialization body"));
        }
        Ok(Self {
            requested,
            r#as,
            body,
        })
    }
}

pub struct ConstructBody {
    pub entries: Vec<Entry>,
    /// The source, written either first as `source..` or last as `..source`.
    pub source: Option<Expr>,
    /// Whether the source is read before the written fields: it was written
    /// first, or no field was written at all. What `cfg` leaves of the entries
    /// does not matter.
    pub front: bool,
}

impl ConstructBody {
    /// Parse a source written first, `source..`, if the next entry is one.
    ///
    /// No entry can be mistaken for it: one starts with attributes, `for<`, or a
    /// member, and none of these parses as a range with a start and no end.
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
        Some(ungroup(*start))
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
                source = Some(ungroup(input.parse()?));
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
        if let Some(source) = source.as_ref().filter(|source| !front && !is_name(source)) {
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
pub struct ConstructInput {
    check: Ident,
    schema: Schema,
    requested: TokenStream,
    constructor: TokenStream,
    pub body: ConstructBody,
}

impl ConstructInput {
    /// Render the final construction expression.
    ///
    /// The entries are the ones that `rustc` keeps, whatever attributes they have, so the
    /// automatic fields are excluded by member alone.
    pub fn expand(&self) -> TokenStream {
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

        // What the construction does with its source: it mentions a name in dead
        // code, or binds a value in front of the literal. Each automatic field
        // reads the name or the local, in parentheses, up to `close`.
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
                if is_name(source) {
                    // Read in place, so that fields can be moved out of it one by
                    // one. The mention counts it as used even if no automatic field
                    // reads it, and its own lints (a deprecated static, say) are
                    // reported even if every read is under `#[allow(deprecated)]`.
                    let name = parens(source.to_token_stream());
                    (Some(quote! { let _ = #name; }), None, Some((name, close)))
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

        // The fields that are written. An entry with `for<X>` stands for every field that
        // fits, unless that has an entry of its own.
        let written = {
            let own = body
                .entries
                .iter()
                .filter(|entry| entry.var.is_none())
                .map(|entry| entry.field.member.to_string())
                .collect::<HashSet<_>>();
            let mut errors = Errors::default();
            let fields = body
                .entries
                .iter()
                .filter_map(|entry| errors.handle(entry.fields(schema, |name| own.contains(name))))
                .flatten()
                .collect::<Vec<_>>();
            match errors.finish_with(fields) {
                Ok(fields) => fields,
                Err(error) => {
                    let error = error.into_compile_error();
                    return quote! { { #error } };
                }
            }
        };

        // The initializer of each field that is not written, in the schema's
        // declaration order. A field that has neither a source nor a default has
        // none and stays missing.
        let fills = {
            let written = written
                .iter()
                .map(|field| field.member.to_string())
                .collect::<HashSet<_>>();
            schema
                .fields
                .iter()
                .filter(|field| !written.contains(&field.target.to_string()))
                .map(|field| {
                    // Whether the target is deprecated is known from the schema:
                    // emitting `#[allow(deprecated)]` unconditionally would turn a
                    // call inside a `#[forbid(deprecated)]` scope into an E0453
                    // hard error.
                    let allow = field.deprecated.then(|| quote! { #[allow(deprecated)] });
                    let target = &field.target;
                    let fill = match source.as_ref().zip(field.r#ref) {
                        None => self.default(field, &marker)?,
                        Some(((source, close), r#ref)) => {
                            let read = {
                                let r#ref = r#ref.then(|| qs! { source.span() => & });
                                let mut member = target.clone();
                                match &mut member {
                                    Member::Named(ident) => ident.set_span(*close),
                                    Member::Unnamed(index) => index.span = *close,
                                }
                                qs! { *close => #r#ref #source.#member }
                            };
                            // A source field of the wrong type is reported at the
                            // source, which does not say which field it is about. As an
                            // argument, the error also points at the function, so the
                            // name of this one is placed at the target field's
                            // definition. The parentheses keep the call itself at the
                            // source, where a lifetime that is too short is reported.
                            let identity = qs! { target.span() => ::core::convert::identity };
                            qs! { *close => (#identity)(#read) }
                        }
                    };
                    Some(qs! { target.span() =>
                        #allow
                        #target: #fill
                    })
                })
                .collect::<Vec<_>>()
        };

        // Written fields stay untouched in the literal: attributes, spans,
        // parentheses, expected types, and temporary lifetime extension are
        // the ones of a native struct literal. Only `_`, which no literal
        // accepts, is replaced by the default that the field declares.
        let written = written.iter().map(|field| {
            let Expr::Infer(placeholder) = &field.expr else {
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
        // read before the written fields and a name written last after them.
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
                    #touch
                    #base = #requested::#check(#marker);
                    loop {}
                }
                #bind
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
pub struct PreparedConstruct {
    pub left: Vec<Index>,
    pub construct: ConstructInput,
}

impl Parse for PreparedConstruct {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input => [left: Vec<Index>], construct: ConstructInput)
    }
}
