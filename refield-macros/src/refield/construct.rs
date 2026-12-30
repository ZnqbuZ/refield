use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use std::collections::HashSet;
use syn::parse::discouraged::Speculative;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{
    Error, Expr, ExprRange, FieldValue, Index, Member, RangeLimits, Result, Token, TypePath,
};

use super::call::Paths;
use super::common::{Errors, ToStringExt, is_name, parse, qs, reread};
use super::entry::Entry;
use super::schema::{DefaultValue, FieldIr, Schema};

/// The body of a construction, which is what the user has written between the braces.
pub struct ConstructBody {
    /// The locations in front of the first token and behind the last one. See [`around`].
    around: (Span, Span),
    pub entries: Vec<Entry>,
    /// The source, which is written first, as `source..`, or last, as `..source`.
    pub source: Option<Expr>,
    /// Whether the source is read before the written fields. This is the case if it is written
    /// first, or if there are no written fields. Fields that are disabled by a `cfg` count as
    /// well.
    pub front: bool,
}

impl ConstructBody {
    /// Parses a source at the beginning of the body, `source..`. Returns `None` and leaves
    /// `input` as it is if there is something else.
    ///
    /// This never takes a field for a source. A field starts with an attribute, with `for<`, or
    /// with its name, and a range without an end does not look like any of these.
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
        let around = around(input.cursor().token_stream());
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
        // In `Target { a: 1, ..make_raw() }`, the source would have to be evaluated after `a`,
        // as in any struct literal. But the automatic fields need the value in a variable, and
        // the `let` for it comes before the literal, and so before `a`.
        if let Some(source) = source.as_ref().filter(|source| !front && !is_name(source)) {
            return Err(Error::new_spanned(
                source,
                "a value source cannot follow written fields; write it first as `source..`, or bind it to a local and spread the local",
            ));
        }
        Ok(Self {
            around,
            entries,
            source,
            front,
        })
    }
}

/// The input of `construct!`: a construction, together with the schema of the struct.
pub struct ConstructInput {
    /// The name of the struct, or of the alias with the schema.
    ident: Ident,
    /// The name of the struct that the schema belongs to, at the location of its definition.
    Struct: Ident,
    /// The name of the method that identifies the struct. See
    /// [`DerivedStruct`](super::derive::DerivedStruct).
    check: Ident,
    schema: Schema,
    /// `Target! { ... }` names no type, so there are no paths in the input. The path is then
    /// `ident`, at the location of the body.
    paths: Paths,
    pub body: ConstructBody,
}

impl ConstructInput {
    /// Generates the construction, which is a block that ends with the struct literal.
    ///
    /// An entry counts as a written field whatever attributes it has. If a `cfg` disables
    /// entries, they have to be removed from `body` first. See [`PreparedInput`].
    pub fn expand(&self) -> TokenStream {
        let Self {
            Struct,
            check,
            schema,
            paths: Paths { outer, list },
            body,
            ..
        } = self;
        // The span `outer` belongs to `refield!`, which the user has called. So does the generated
        // code that errors point to: the name of the method `check`, the comparison of the types,
        // the code that reads the source, and the braces of the literal. Its locations are in the
        // code of the user. If one of them is in a macro of another crate, the compiler shows the
        // call of the macro that the code belongs to instead. For code of `construct!`, this would
        // be the definition of the struct, which is the location of the companion macro.
        let outer = *outer;
        let check = Ident::new(&check.to_string(), outer);
        let (Constructor, others) = list
            .split_last()
            .expect("`parse` adds a path if there is none");

        // The argument for all methods of the struct, a `PhantomData` of the struct. The code that
        // never runs determines its generic arguments: it calls `check` and compares the types that
        // the user has written. The methods that return defaults get the same variable, so the
        // compiler knows the generic arguments there, even if the user has not written them.
        //
        // The type is `PhantomData<fn() -> Self>`, which is always `Send`. A written field can
        // contain an `await`, and the future then holds this variable. With `PhantomData<Self>`,
        // the future would not be `Send` for a struct that is not.
        let marker = format_ident!(
            "__refield_marker",
            span = Span::mixed_site().located_at(outer)
        );
        let base = format_ident!(
            "__refield_base",
            span = Span::mixed_site().located_at(outer)
        );

        // Returns `tokens` in parentheses, for an error that starts at the location `start`.
        let parens = |start: Span, tokens: TokenStream| {
            let mut group = Group::new(Delimiter::Parenthesis, tokens);
            group.set_span(outer.located_at(start));
            group
        };

        // Every type that the user has written has to be the struct that the schema belongs to.
        // Only this struct has the method `check`. The trait `__RefieldFallback` gives all types a
        // method with the same name, and the compiler only uses it for a type that does not have
        // its own.
        //
        // Both methods have the same parameters and return two values. The first one is a `Self`.
        // The second one can have any type if it comes from the method of the struct, and is
        // another `Self` if it comes from the method of the trait. So a wrong type is an ordinary
        // error:
        //
        // - The second value for the type of the literal has to be a `SchemaOfTarget`, an empty
        //   struct that only exists for the error: "expected `SchemaOfTarget`, found `Other`". Its
        //   name has the location of the struct definition, so the compiler shows this as well.
        // - The first values have to have the same type. For `Alias as Target`, the error is
        //   "expected `Target`, found `Other`". If only the generic arguments are different, it is
        //   "expected `Target<u8>`, found `Target<u16>`".
        //
        // The user can leave out generic arguments. The compiler only infers them in an expression
        // such as `Alias::check`, so the types are compared by the values of this method.
        let Expected = format_ident!("SchemaOf{}", Struct, span = outer.located_at(Struct.span()));
        let compared = |Type: &TypePath, values: TokenStream, index| {
            let (start, end) = around(Type);
            let values = parens(start, values);
            let index = Index {
                index,
                span: outer.located_at(end),
            };
            quote_spanned! { outer => #values.#index }
        };
        let second = compared(Constructor, base.to_token_stream(), 1);
        let others = others.iter().map(|Other| {
            compared(
                Other,
                quote_spanned! { outer => #Other::#check::<()>(::core::marker::PhantomData) },
                0,
            )
        });

        // Rust has no struct literal for `<T as Trait>::Assoc { ... }` (E0658). But an alias is a
        // valid path whatever it stands for, so this is `Alias::<<T as Trait>::Assoc> { ... }`. It
        // starts and ends where the type does, for errors about the literal.
        let (alias, path) = if Constructor.qself.is_some() {
            let (start, end) = around(Constructor);
            let close = qs! { end => > };
            (
                Some(qs! { start => type __RefieldAlias<T> = T; }),
                qs! { start => __RefieldAlias::<#Constructor #close },
            )
        } else {
            (None, Constructor.to_token_stream())
        };

        // How the fields read the source:
        //
        // - A name, such as `raw`, is read directly, as `(raw).field`. `mention` is a statement
        //   that mentions the name, in dead code.
        // - A value, such as `make_raw()`, is bound to a variable by the statement `bind`, in
        //   front of the literal. The fields then read the variable.
        //
        // `source` is what the fields read, in parentheses, and the span for the `.field`
        // behind it.
        let (mention, bind, source) = match &body.source {
            None => (None, None, None),
            Some(source) => {
                // If a field cannot be read, for example because the source does not have it,
                // the error has to point to the source that the user has written. So the code
                // that reads a field starts with the location of the first token of the source,
                // and ends with that of the last one. These are not the empty locations of
                // [`around`], because the error is only at the name of the field.
                let (open, close) = {
                    let (first, last) = ends(source);
                    (outer.located_at(first), outer.located_at(last))
                };
                if is_name(source) {
                    // Fields can be moved out of a name one by one, so it is not bound to a
                    // variable. With `mention`, the name counts as used even if no field reads
                    // it. The compiler also reports lints about the name there, such as a
                    // deprecated static, because the `#[allow(deprecated)]` on a field may hide
                    // them in the field.
                    let name = parens(open, source.to_token_stream());
                    (Some(quote! { let _ = #name; }), None, Some((name, close)))
                } else {
                    // A value is also bound if no field reads it. So it is always evaluated
                    // once, before every field, and the rest of it is dropped at the end of the
                    // construction.
                    let local = format_ident!(
                        "__refield_source",
                        span = Span::mixed_site().located_at(open)
                    );
                    (
                        None,
                        Some(quote! { let #local = #source; }),
                        Some((parens(open, local.into_token_stream()), close)),
                    )
                }
            }
        };

        // The written fields. An entry with `for<X>` stands for every field that fits and has
        // no entry of its own.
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

        // The initializers of the automatic fields, which are the fields that are not written,
        // in the order of the struct. If a field has neither a source nor a default, this
        // contains `None`.
        let automatic = {
            let written = written
                .iter()
                .map(|field| field.member.to_string())
                .collect::<HashSet<_>>();
            schema
                .fields
                .iter()
                .filter(|field| !written.contains(&field.member.to_string()))
                .map(|field| {
                    // Only a deprecated field gets an `allow`. It is an error (E0453) in code
                    // with `#[forbid(deprecated)]`, which should be able to construct all other
                    // structs.
                    let allow = field.deprecated.then(|| quote! { #[allow(deprecated)] });
                    let member = &field.member;
                    let value = match source.as_ref().zip(field.r#ref) {
                        None => self.default(&marker, field)?,
                        Some(((source, close), r#ref)) => {
                            let read = {
                                let r#ref = r#ref.then(|| quote_spanned! { source.span() => & });
                                let mut member = member.clone();
                                match &mut member {
                                    Member::Named(ident) => ident.set_span(*close),
                                    Member::Unnamed(index) => index.span = *close,
                                }
                                quote_spanned! { *close => #r#ref #source.#member }
                            };
                            // If the field of the source has the wrong type, the error points
                            // to the source, where the name of the field is missing. But for
                            // the argument of a function, the compiler also shows where the
                            // function comes from. The location of this function is the field
                            // in the struct definition, so the user sees which field it is. The
                            // parentheses around the function keep the location of the call at
                            // the source, where the compiler reports a lifetime that is too
                            // short.
                            let identity = qs! { member.span() => ::core::convert::identity };
                            quote_spanned! { *close => (#identity)(#read) }
                        }
                    };
                    Some(qs! { member.span() =>
                        #allow
                        #member: #value
                    })
                })
                .collect::<Vec<_>>()
        };

        // A written field is inserted as the user has written it, so it behaves like in any
        // struct literal. Only `_` is replaced, by the default of the field, because it is not
        // an expression.
        let written = written.iter().map(|field| {
            let Ok(placeholder) = reread::<Token![_]>(&field.expr) else {
                return field.to_token_stream();
            };
            FieldValue {
                expr: Expr::Verbatim({
                    let name = field.member.to_string();
                    match schema
                        .fields
                        .iter()
                        .find(|field| field.member.to_string() == name)
                    {
                        Some(field) => self.default(&marker, field).unwrap_or_else(|| {
                            let message = format!(
                                "`{name}` declares no default for `_` to take; \
                                add `#[refield(default)]` to the field, or write a value"
                            );
                            qs! { placeholder.span() => ::core::compile_error!(#message) }
                        }),
                        // The struct has no such field, which the compiler reports.
                        None => qs! { placeholder.span() => () },
                    }
                }),
                ..field.clone()
            }
            .into_token_stream()
        });
        // The fields of a struct literal are evaluated in the order in which they are written.
        // The automatic fields read the source, so their place decides when that happens.
        let fields = {
            let automatic = automatic.iter().flatten().cloned();
            if body.front {
                automatic.chain(written).collect::<Vec<_>>()
            } else {
                written.chain(automatic).collect::<Vec<_>>()
            }
        };

        // The first value in `base` is the struct, and `..base.0` gives the literal the same type.
        // So the generic arguments of all types that the user has written apply to the literal. If
        // the literal were the argument of a function instead, its temporaries would be dropped too
        // early.
        //
        // `base` never has a value: it is only assigned in dead code, and the literal does not
        // read it, because it contains every field. So a `const fn` does not have to drop it. It
        // cannot drop the compared values either, so they are in a `match` that never ends.
        //
        // If a field has no value, `..base.0` is left out. The compiler then reports the missing
        // field (E0063), and not that `base` has no value.
        let update = automatic
            .iter()
            .all(Option::is_some)
            .then(|| quote_spanned! { outer => ..#base.0 });
        let literal = quote_spanned! { outer =>
            #path {
                #(#fields,)*
                #update
            }
        };
        // The edition of the braces decides how long the temporaries in the last expression of
        // a block live. These braces belong to this crate, which uses Rust 2021. So the
        // temporaries live to the end of the statement of the user, like in a struct literal
        // without a block in every edition.
        //
        // Clippy always reports `..base.0`, because the literal contains every field. The `allow`
        // is on an inner block, since the statements in front of it contain the source, which
        // is code of the user.
        qs! { outer =>
            {
                let #marker = ::core::marker::PhantomData;
                let #base;
                if false {
                    #mention
                    trait __RefieldFallback: ::core::marker::Sized {
                        fn #check<Any>(
                            _: ::core::marker::PhantomData<fn() -> Self>,
                        ) -> (Self, Self) {
                            loop {}
                        }
                    }
                    impl<T> __RefieldFallback for T {}
                    #base = #Constructor::#check(#marker);
                    {
                        struct #Expected;
                        let _: #Expected = #second;
                    }
                    match [#base.0, #(#others),*] {
                        _ => loop {}
                    }
                }
                #bind
                #[allow(clippy::needless_update)]
                {
                    #alias
                    #literal
                }
            }
        }
    }

    /// Returns the code for the default of `field`, or `None` if the field has no default.
    fn default(&self, marker: &Ident, field: &FieldIr) -> Option<TokenStream> {
        let Constructor = self.paths.list.last();
        Some(match field.default.as_ref()? {
            DefaultValue::Trait(span) => qs! { *span => ::core::default::Default::default() },
            DefaultValue::Helper(helper) => {
                // If a bound of the default is not satisfied, the compiler reports the argument,
                // at the place where the macro is called that the name of the method belongs to.
                // For the companion macro, this would be the definition of the struct. So the name
                // has to belong to `construct!`, like the argument.
                let span = helper.span();
                let helper = Ident::new(&helper.to_string(), Span::mixed_site().located_at(span));
                qs! { span => #Constructor::#helper(#marker) }
            }
        })
    }
}

impl Parse for ConstructInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut construct = parse!(input =>
            ident: Ident,
            Struct: Ident,
            check: Ident,
            [schema: Schema],
            paths: Paths,
            {body: ConstructBody},
        )?;
        if construct.paths.list.is_empty() {
            // The name is from the companion macro, so it has the location of the struct
            // definition. But an error should point to the construction. The companion macro does
            // not know where it is called, only the tokens of the body have a location there. So
            // the path starts in front of the first token of the body and ends behind the last
            // one.
            //
            // The path belongs to `construct!`. If it belonged to the companion macro, which can be
            // in the same crate as the body, the compiler would suggest changes to the body, such
            // as `Some(a: 1)`.
            let (start, end) = construct.body.around;
            let mixed = Span::mixed_site();
            let mut ident = construct.ident.clone();
            ident.set_span(mixed);
            construct.paths.outer = mixed.located_at(end);
            construct.paths.add(ident, start, end)?;
        }
        Ok(construct)
    }
}

/// Returns the locations of the first and the last token of `tokens`.
///
/// The compiler cannot show an error that reaches from one file to another. This would happen if
/// the first token is in a macro of the user, and the last one in the call of this macro. Both
/// locations are then the location of the first token.
fn ends(tokens: impl ToTokens) -> (Span, Span) {
    let mut spans = tokens
        .into_token_stream()
        .into_iter()
        .map(|tree| tree.span());
    let first = spans.next().unwrap_or_else(Span::call_site);
    (
        first,
        spans
            .last()
            .filter(|last| last.file() == first.file())
            .unwrap_or(first),
    )
}

/// Returns the empty locations in front of the first token of `tokens` and behind the last one.
/// They are for generated code with an error that reaches from one to the other.
///
/// If such code had the location of a token, an editor that looks up this token would find the
/// generated code as well.
pub fn around(tokens: impl ToTokens) -> (Span, Span) {
    let (first, last) = ends(tokens);
    // The unit tests do not run in the compiler, so they cannot create empty locations.
    if proc_macro::is_available() {
        (first.unwrap().start().into(), last.unwrap().end().into())
    } else {
        (first, last)
    }
}

/// The input of `prepared!`: the names of the entries that are left after the compiler has
/// applied their attributes, and the input of `construct!`, with all entries.
pub struct PreparedInput {
    pub left: Vec<Ident>,
    pub construct: ConstructInput,
}

impl Parse for PreparedInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        parse!(input => [left: Vec<Ident>], construct: ConstructInput)
    }
}
