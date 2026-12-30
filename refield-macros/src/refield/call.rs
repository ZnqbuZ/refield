use proc_macro2::{Group, Ident, Span, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::token::Brace;
use syn::{Path, Result, Token, Type, TypePath, parse2};

use super::common::{bare, qs};

/// The input of `refield!`, such as `Alias as Schema { port: 80, ..raw }`.
pub struct CallInput {
    /// The type in front of `as`, if there is one. This is an alias or an associated type that has
    /// no schema.
    pub Requested: Option<TypePath>,
    /// The type that says which struct this is.
    pub Schema: TypePath,
    /// The body, together with its braces.
    pub body: TokenTree,
}

impl Parse for CallInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let Type = input.parse()?;
        let (Requested, Schema) = if input.parse::<Option<Token![as]>>()?.is_some() {
            (Some(Type), input.parse()?)
        } else {
            (None, Type)
        };
        if !input.peek(Brace) {
            return Err(input.error("expected `{` after type path"));
        }
        Ok(Self {
            Requested,
            Schema,
            body: input.parse()?,
        })
    }
}

/// The paths of the type that is constructed. These are `Alias` and `Target` for
/// `Alias as Target { ... }`. All of them have to be the same type. The last one is the path of
/// the struct literal.
///
/// In the input of a macro, they are in parentheses.
pub struct Paths {
    /// The location of the whole `refield!(...)`. The parentheses have it.
    pub outer: Span,
    pub list: Vec<TypePath>,
}

impl Paths {
    /// Adds a path that the user has not written in the construction. The struct literal then has
    /// this path.
    ///
    /// An error about the literal, such as a missing field, reaches from the first token of its
    /// path to the last one, so these get the locations `first` and `last`. The last token comes
    /// from `::<>`, because a name is only one token. It belongs to the same macro as the first
    /// one. Otherwise, the error would only reach to the end of the first token.
    ///
    /// All others stay where they are, because the compiler would report an error in a generic
    /// argument once for each location.
    pub fn add(&mut self, path: impl ToTokens, first: Span, last: Span) -> Result<()> {
        let mut path = path.into_token_stream().into_iter().collect::<Vec<_>>();
        if let Some(start) = path.first_mut() {
            let span = start.span();
            start.set_span(span.located_at(first));
            path.extend(quote_spanned! { span.located_at(last) => ::<> });
        }
        self.list.push(parse2(path.into_iter().collect())?);
        Ok(())
    }
}

impl Parse for Paths {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let group = input.parse::<Group>()?;
        let list = Punctuated::<_, Token![,]>::parse_terminated.parse2(group.stream())?;
        Ok(Self {
            outer: group.span(),
            list: list.into_iter().collect(),
        })
    }
}

impl ToTokens for Paths {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { outer, list } = self;
        tokens.extend(quote_spanned! { *outer => (#(#list),*) });
    }
}

/// The macro that `refield!` calls for a type.
pub enum Callee {
    /// The companion macro of a struct or of a type alias.
    Companion(Path),
    /// The macro of the annotated `impl` block around the construction. It finds the types of
    /// the block by their names: `Self`, or `Assoc` for `Self::Assoc` and
    /// `<Self as Trait>::Assoc`.
    ///
    /// `Trait` is not compared with the trait of the block, because it may be imported under
    /// another name. If it really is another trait, the macro may use the schema of the wrong
    /// struct. That is an error, because the compiler checks that the type is this struct.
    Context(Ident),
}

impl Callee {
    /// Returns `None` if `Type` does not say which struct it is, such as `()` or
    /// `<T as Trait>::Assoc`.
    pub fn new(Type: &Type) -> Option<Self> {
        let TypePath { qself, path, .. } = bare(Type)?;
        let segments = path.segments.iter().collect::<Vec<_>>();
        match (&qself, &segments[..]) {
            (None, [this]) if this.ident == "Self" => Some(Self::Context(this.ident.clone())),
            (None, [this, assoc]) if this.ident == "Self" => {
                Some(Self::Context(assoc.ident.clone()))
            }
            // In front of the name of a struct are only modules. `Self` and generic arguments belong
            // to a type, so `Self::A::B` and `Model<u8>::Config` are associated types.
            (None, _) => segments
                .iter()
                .rev()
                .skip(1)
                .all(|module| module.ident != "Self" && module.arguments.is_none())
                .then(|| Self::Companion(path.clone())),
            (Some(qself), _) => match (Self::new(&qself.ty)?, &segments[qself.position..]) {
                (Self::Context(this), [assoc]) if this == "Self" => {
                    Some(Self::Context(assoc.ident.clone()))
                }
                _ => None,
            },
        }
    }

    /// Generates the call of this macro.
    pub fn call(&self, paths: &Paths, body: &TokenTree) -> TokenStream {
        match self {
            Self::Companion(path) => quote! { #path! { @__refield_call #paths, #body } },
            // If there is no annotated block, the compiler reports that it cannot find the macro.
            // That is why the name of the macro says what is missing.
            Self::Context(name) => qs! { name.span() =>
                __refield_self_requires_a_refieldable_impl! { #name, #paths, #body }
            },
        }
    }
}
