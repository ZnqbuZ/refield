//! Helpers that have nothing to do with what the macros of this crate generate.
//!
//! `optionize` has such a file as well. An item that is in both files has to be the same in
//! both, so change it in both. From the parent module, this file only uses `NAME`, the name of
//! the attribute that configures the macros. [`carry`] also uses the macros `Prepare` and
//! `discard` of this crate.

use darling::FromMeta;
use darling::ast::NestedMeta;
use darling::util::parse_attribute_to_meta_list;
use proc_macro2::{Group, Ident, Span, TokenStream, TokenTree};
use quote::{IdentFragment, ToTokens, quote};
use std::collections::BTreeMap;
use std::fmt::{self, Formatter};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;
use std::{env, mem, slice};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Block, Data, DeriveInput, Error, Expr, Field, Index, Item, Member, Meta, MetaList,
    Path, PathArguments, PathSegment, Result, Stmt, Token, Type, TypePath, WherePredicate,
    parse_str, parse2,
};
use unicode_ident::is_xid_continue;

use super::NAME;

// `quote!` for generated code. If the compiler reports an error in this code, it points to
// `$span`.
//
// Only the location comes from `$span`. Otherwise, the compiler treats the tokens as written in
// this crate: it parses them in the edition of this crate and not in that of the user's crate,
// and lints can tell that the code is generated. Tokens that are inserted with `#` keep their
// own spans.
macro_rules! qs {
    ($span:expr => $($tt:tt)*) => {
        ::quote::quote_spanned! { ::proc_macro2::Span::mixed_site().located_at($span) => $($tt)* }
    };
}

pub(crate) use qs;

/// Implements the method `parse` of a struct that one macro of this crate passes to another, by
/// parsing its fields one after another.
///
/// An example is `(vis: Visibility), ident: Ident, [body: Body]`. A field in parentheses,
/// brackets, or braces is parsed from everything in there. If all fields are in braces, the
/// struct is expected to be in braces as well.
macro_rules! parse {
    ($input:ident => { $($rest:tt)* }) => {{
        let outer;
        syn::braced!(outer in $input);
        parse!(@body outer () $($rest)*)
    }};
    ($input:ident => $($rest:tt)*) => {{
        parse!(@body $input () $($rest)*)
    }};

    (@body $stream:ident ($($names:ident)*) $(,)?) => {{
        $stream.parse::<Option<syn::Token![,]>>()?;
        Ok::<Self, syn::Error>(Self { $($names),* })
    }};
    (@body $stream:ident ($($names:ident)*) , $($rest:tt)+) => {{
        $stream.parse::<syn::Token![,]>()?;
        parse!(@body $stream ($($names)*) $($rest)+)
    }};
    (@body $stream:ident ($($names:ident)*) ($name:ident : $($Type:tt)+) $($rest:tt)*) => {{
        let content;
        syn::parenthesized!(content in $stream);
        let $name = parse!(@val content, $($Type)+);
        parse!(@body $stream ($($names)* $name) $($rest)*)
    }};
    (@body $stream:ident ($($names:ident)*) [$name:ident : $($Type:tt)+] $($rest:tt)*) => {{
        let content;
        syn::bracketed!(content in $stream);
        let $name = parse!(@val content, $($Type)+);
        parse!(@body $stream ($($names)* $name) $($rest)*)
    }};
    (@body $stream:ident ($($names:ident)*) {$name:ident : $($Type:tt)+} $($rest:tt)*) => {{
        let content;
        syn::braced!(content in $stream);
        let $name = parse!(@val content, $($Type)+);
        parse!(@body $stream ($($names)* $name) $($rest)*)
    }};
    (@body $stream:ident ($($names:ident)*) $name:ident : $Type:ident $(<$Inner:ident>)? $($rest:tt)*) => {{
        let $name = parse!(@val $stream, $Type $(<$Inner>)?);
        parse!(@body $stream ($($names)* $name) $($rest)*)
    }};

    (@val $stream:ident, bool) => {
        $stream.parse::<syn::LitBool>()?.value
    };
    (@val $stream:ident, Option<$Type:ident>) => {
        if $stream.is_empty() {
            None
        } else {
            Some(parse!(@val $stream, $Type))
        }
    };
    (@val $stream:ident, Vec<$Type:ident>) => {
        $stream
            .parse_terminated($Type::parse, syn::Token![,])?
            .into_iter()
            .collect::<Vec<_>>()
    };
    (@val $stream:ident, $Type:ident) => {
        $stream.parse::<$Type>()?
    };
}

pub(crate) use parse;

/// Collects errors, so that the user sees all of them at once.
///
/// darling has an `Accumulator` for this, but only for its own errors. If an error of syn is
/// converted into one of those, it loses the end of its span and every message except the
/// first.
#[derive(Default)]
pub struct Errors(Option<Error>);

impl Errors {
    pub fn push(&mut self, error: impl Into<Error>) {
        let error = error.into();
        match &mut self.0 {
            Some(errors) => errors.combine(error),
            None => self.0 = Some(error),
        }
    }

    /// Returns the value of `result`. If it is an error, adds that to the others and returns
    /// `None`.
    pub fn handle<T>(&mut self, result: std::result::Result<T, impl Into<Error>>) -> Option<T> {
        result.map_err(|error| self.push(error)).ok()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Returns `value`, or all collected errors if there are any.
    pub fn finish_with<T>(self, value: T) -> Result<T> {
        match self.0 {
            Some(errors) => Err(errors),
            None => Ok(value),
        }
    }
}

/// Parses `expr` again, as a `Parsed`.
///
/// darling provides the value of an option as an expression, even if it is meant to be
/// something else, such as a type.
pub fn reread<Parsed: Parse>(expr: &Expr) -> darling::Result<Parsed> {
    match expr {
        // If the value comes from a fragment of a `macro_rules!`, such as `$ty:ty`, it is in a
        // group without visible delimiters.
        Expr::Group(group) => reread(&group.expr),
        _ => Ok(parse2(expr.to_token_stream())?),
    }
}

/// Code that the user writes in an option, together with the bounds that this code needs, as in
/// `where T: Display |value| value.to_string()`. The bounds are optional.
#[derive(Debug)]
pub struct Bounded<Code> {
    pub bounds: Vec<WherePredicate>,
    pub code: Code,
}

impl<Code: Parse> Parse for Bounded<Code> {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut bounds = Vec::new();
        if input.parse::<Option<Token![where]>>()?.is_some() {
            // There is no token between the bounds and the code. So read bounds for as long as
            // the input can be parsed as one. What follows is the code.
            while input.fork().parse::<WherePredicate>().is_ok() {
                bounds.push(input.parse()?);
                if input.parse::<Option<Token![,]>>()?.is_none() {
                    break;
                }
            }
        }
        let code = input.parse()?;
        // The code may end in a comma, which is usual if it is on a line of its own.
        input.parse::<Option<Token![,]>>()?;
        Ok(Self { bounds, code })
    }
}

/// Accepts `key = code` and `key(code)`. Only the second form can have bounds, as in
/// `key(where T: Trait code)`.
impl<Code: Parse + From<Expr>> FromMeta for Bounded<Code> {
    fn from_meta(meta: &Meta) -> darling::Result<Self> {
        match meta {
            Meta::List(list) => Ok(list.parse_args()?),
            Meta::NameValue(value) => Ok(Self {
                bounds: Vec::new(),
                code: value.value.clone().into(),
            }),
            Meta::Path(_) => Err(darling::Error::unsupported_format("word")),
        }
        .map_err(|error: darling::Error| error.with_span(meta))
    }
}

/// Parses the arguments of an attribute macro.
///
/// If an argument is invalid, its error is added to `errors`, and the other arguments still
/// apply. If they were ignored as well, the generated code would not be what the user expects,
/// and cause more errors that have nothing to do with the actual mistake.
pub fn read<Args: FromMeta + Default>(args: TokenStream, errors: &mut Errors) -> Args {
    let mut metas = errors
        .handle(NestedMeta::parse_meta_list(args))
        .unwrap_or_default();
    errors.handle(Args::from_list(&metas)).unwrap_or_else(|| {
        metas.retain(|meta| Args::from_list(slice::from_ref(meta)).is_ok());
        Args::from_list(&metas).unwrap_or_default()
    })
}

/// Whether `attr` is the attribute that configures the macros of this crate.
pub fn is_own(attr: &Attribute) -> bool {
    attr.path()
        .segments
        .last()
        .is_some_and(|segment| segment.ident == NAME)
}

/// Parses the attributes among `attrs` that configure the macros of this crate, as if their
/// arguments were written in a single attribute.
pub fn merge<Args: FromMeta + Default>(attrs: &[Attribute]) -> Result<Args> {
    let mut errors = Errors::default();
    let metas = attrs
        .iter()
        .filter(|attr| is_own(attr))
        .filter_map(|attr| {
            errors.handle(
                parse_attribute_to_meta_list(attr)
                    .map_err(Error::from)
                    .and_then(|list| NestedMeta::parse_meta_list(list.tokens)),
            )
        })
        .flatten()
        .collect::<Vec<_>>();
    let args = errors.handle(Args::from_list(&metas)).unwrap_or_default();
    errors.finish_with(args)
}

/// Removes the attributes for which `keep` returns `false`, from `item` and from everything
/// that is declared in it, such as fields and methods.
///
/// Attributes in the body of a method stay, because a struct that is defined there can have its
/// own derives.
pub fn retain(item: &mut Item, keep: impl FnMut(&Attribute) -> bool) {
    struct Retain<Keep>(Keep);

    impl<Keep: FnMut(&Attribute) -> bool> VisitMut for Retain<Keep> {
        fn visit_attributes_mut(&mut self, attrs: &mut Vec<Attribute>) {
            attrs.retain(&mut self.0);
        }

        fn visit_block_mut(&mut self, _: &mut Block) {}

        fn visit_expr_mut(&mut self, _: &mut Expr) {}

        fn visit_item_mut(&mut self, _: &mut Item) {}
    }

    visit_mut::visit_item_mut(&mut Retain(keep), item);
}

/// Returns `item` with the attributes `attrs`. These can contain paths such as
/// `$crate::Prepare`, if they are written with [`qs!`].
///
/// `$crate` is the crate that defines a macro, but only a `macro_rules!` can use it. So the
/// result defines such a macro and calls it with `item`. A path such as `::refield` would not
/// always work, because the crate of the user may only know this one through a reexport.
pub fn attributed(attrs: &TokenStream, item: &TokenStream) -> TokenStream {
    qs! { Span::call_site() =>
        macro_rules! __refield_attributed {
            ($($item:tt)*) => { #attrs $($item)* };
        }
        __refield_attributed! { #item }
    }
}

/// Returns a struct called `name` that contains the code `carried`, so that the compiler
/// applies the attributes in the code. `Prepare` then receives the struct. See `Prepare` for
/// more.
///
/// The code is a statement in the length of an array, since that can be any statement. The code
/// does not have to compile, because `discard` deletes the struct before the compiler checks
/// it.
pub fn carry(name: &Ident, carried: &TokenStream) -> TokenStream {
    attributed(
        &qs! { Span::call_site() => #[derive($crate::Prepare)] #[$crate::discard] },
        &quote! { struct #name([(); { #carried 0 }]); },
    )
}

/// Returns the name and the statement that [`carry`] has put into a struct.
pub fn carried(input: DeriveInput) -> Option<(Ident, Stmt)> {
    let Data::Struct(data) = input.data else {
        return None;
    };
    let Type::Array(array) = data.fields.into_iter().next()?.ty else {
        return None;
    };
    let Expr::Block(block) = array.len else {
        return None;
    };
    Some((input.ident, block.block.stmts.into_iter().next()?))
}

/// Whether `attrs` contains `#[deprecated]`. Only the last segment of a path matters, like for
/// [`is_own`].
pub fn is_deprecated(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "deprecated")
    })
}

/// Returns the attributes among `attrs` that set lint levels, such as `#[allow(...)]`, for use
/// on the code that is generated for the item with these attributes. The built-in derives copy
/// them as well.
///
/// Two of them are changed:
///
/// - `expect` becomes `allow`. The compiler warns if an expected lint does not occur. It occurs
///   in the item, but not necessarily in the generated code.
/// - `forbid` becomes `deny`. With `forbid`, each `allow` in the generated code would be an
///   error.
pub fn lints(attrs: &[Attribute]) -> impl Iterator<Item = TokenStream> + '_ {
    attrs.iter().filter_map(|attr| {
        let Meta::List(MetaList { path, tokens, .. }) = &attr.meta else {
            return None;
        };
        match &*path.get_ident()?.to_string() {
            "allow" | "warn" | "deny" => Some(quote! { #attr }),
            "expect" => Some(quote! { #[allow(#tokens)] }),
            "forbid" => Some(quote! { #[deny(#tokens)] }),
            _ => None,
        }
    })
}

/// Whether `expr` is a name such as `raw`, or a field of one, such as `self.raw`.
///
/// The generated code can contain such an expression several times, because this runs no code
/// of the user. A call, `*`, or an index may run code, and the syntax does not tell whether it
/// does.
pub fn is_name(expr: &Expr) -> bool {
    match expr {
        Expr::Path(_) => true,
        Expr::Field(field) => is_name(&field.base),
        Expr::Paren(paren) => is_name(&paren.expr),
        Expr::Group(group) => is_name(&group.expr),
        _ => false,
    }
}

/// Whether `expr` is a block `const { ... }`, possibly in parentheses or in braces.
pub fn is_const(expr: &Expr) -> bool {
    match expr {
        Expr::Const(_) => true,
        Expr::Block(block) if block.attrs.is_empty() && block.label.is_none() => {
            matches!(&block.block.stmts[..], [Stmt::Expr(expr, None)] if is_const(expr))
        }
        Expr::Paren(paren) => is_const(&paren.expr),
        Expr::Group(group) => is_const(&group.expr),
        _ => false,
    }
}

/// Returns `expr` as the body of a method.
///
/// If it is a block, this only returns the statements in it. With its braces, the method would
/// contain a block in a block, about which `unused_braces` warns.
///
/// Anything else is a statement without a semicolon. `match value { ... } + 1` would end after
/// the `}` there. For such an expression, `syn` adds parentheses.
pub fn block(expr: &Expr) -> TokenStream {
    match expr {
        Expr::Block(block) if block.attrs.is_empty() && block.label.is_none() => {
            let stmts = &block.block.stmts;
            quote! { #(#stmts)* }
        }
        _ => Stmt::Expr(expr.clone(), None).into_token_stream(),
    }
}

/// Returns `text` as a token, which is an identifier or a number. A keyword becomes a raw
/// identifier.
fn token(text: &str, span: Span) -> Result<TokenTree> {
    let mut token = parse_str::<TokenTree>(text)
        .map_err(|_| Error::new(span, format!("`{text}` is neither a name nor a number")))?;
    if let TokenTree::Ident(ident) = &mut token {
        match text {
            // These cannot be raw identifiers. The compiler reports them if they are not
            // allowed.
            "self" | "Self" | "super" | "crate" | "_" => {}
            // `gen` is a keyword since Rust 2024, which `syn` does not know.
            _ if text == "gen" || parse_str::<Ident>(text).is_err() => {
                *ident = Ident::new_raw(text, span);
            }
            _ => {}
        }
    }
    token.set_span(span);
    Ok(token)
}

/// Splits `name` at each `var` in it that is a whole word. The words of a name are separated by
/// `_`: with `X` as `var`, `new_X` becomes `new_` and an empty string, but `MAX` stays as it
/// is.
pub fn split<'a>(name: &'a str, var: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (index, _) in name.match_indices(var) {
        let (before, after) = (&name[..index], &name[index + var.len()..]);
        if (before.is_empty() || before.ends_with('_'))
            && (after.is_empty() || after.starts_with('_'))
        {
            parts.push(&name[start..index]);
            start = index + var.len();
        }
    }
    parts.push(&name[start..]);
    parts
}

/// Replaces `var` by `text` in all identifiers in `tokens`. As in [`split`], `var` has to be a
/// whole word: with `host` for `X`, `raw.old_X` becomes `raw.old_host`.
pub fn replace(tokens: TokenStream, var: &str, text: &str) -> Result<TokenStream> {
    tokens
        .into_iter()
        .map(|tree| {
            Ok(match tree {
                TokenTree::Group(group) => {
                    let mut replaced =
                        Group::new(group.delimiter(), replace(group.stream(), var, text)?);
                    replaced.set_span(group.span());
                    TokenTree::Group(replaced)
                }
                TokenTree::Ident(ident) => {
                    let name = ident.unraw().to_string();
                    match &split(&name, var)[..] {
                        [_] => TokenTree::Ident(ident),
                        parts => token(&parts.join(text), ident.span())?,
                    }
                }
                tree => tree,
            })
        })
        .collect()
}

/// Returns the name of `field`, or its `index` in a tuple struct, for use in a struct literal.
pub fn member(field: &Field, index: usize) -> Member {
    match &field.ident {
        // The identifier is always raw. The struct and the literal may be in crates with
        // different editions, so the name can be a keyword in only one of them.
        Some(ident) => Member::Named(Ident::new_raw(&ident.unraw().to_string(), ident.span())),
        None => Member::Unnamed(Index {
            index: index as u32,
            span: field.ty.span(),
        }),
    }
}

/// Adds `to_string` to types of syn that do not implement `Display`.
///
/// The text is used in messages and in generated names, so the `r#` of a raw identifier is left
/// out.
pub trait ToStringExt {
    fn to_string(&self) -> String;
}

impl ToStringExt for Member {
    fn to_string(&self) -> String {
        match self {
            Member::Named(ident) => ident.unraw().to_string(),
            Member::Unnamed(index) => index.index.to_string(),
        }
    }
}

/// Whether `path` is exactly `Self`.
pub fn is_self(path: &Path) -> bool {
    path.segments.len() == 1 && path.segments[0].ident == "Self"
}

/// Returns the first segment of `path` that has generic arguments, but not the last segment. If
/// there is one, the path is an associated type, such as `Model<u8>::Config`, because modules
/// have no generic arguments.
pub fn associated(path: &Path) -> Option<&PathSegment> {
    path.segments
        .iter()
        .take(path.segments.len().saturating_sub(1))
        .find(|segment| !segment.arguments.is_none())
}

/// Returns `path` without the generic arguments at its end, such as `Model` for `Model<u8>`.
/// This can be the path of a macro with the name of the type.
pub fn bare(path: &Path) -> Path {
    let mut path = path.clone();
    if let Some(last) = path.segments.last_mut() {
        last.arguments = PathArguments::None;
    }
    path
}

/// Returns `Type` as it is written in an expression, with `::` in front of generic arguments,
/// such as `Model::<u8>` for `Model<u8>`.
///
/// In `<Model<u8> as Trait>::Assoc`, everything between the outer `<` and `>` stays as it is,
/// because this part is written as a type in an expression, too.
pub fn turbofish(mut Type: TypePath) -> TypePath {
    for segment in Type
        .path
        .segments
        .iter_mut()
        .skip(Type.qself.as_ref().map_or(0, |qself| qself.position))
    {
        if let PathArguments::AngleBracketed(arguments) = &mut segment.arguments {
            arguments.colon2_token.get_or_insert_with(Default::default);
        }
    }
    Type
}

// region id

static COUNTERS: Mutex<BTreeMap<u64, usize>> = Mutex::new(BTreeMap::new());

/// Hashes tokens together with their position in the source.
trait HashExt {
    fn hash(&self, hasher: &mut impl Hasher);
}

impl HashExt for Span {
    fn hash(&self, hasher: &mut impl Hasher) {
        self.file().hash(hasher);
        self.start().hash(hasher);
        self.end().hash(hasher);
    }
}

impl HashExt for TokenTree {
    fn hash(&self, hasher: &mut impl Hasher) {
        self.span().hash(hasher);
        mem::discriminant(self).hash(hasher);
        match self {
            TokenTree::Group(group) => {
                mem::discriminant(&group.delimiter()).hash(hasher);
                group.span_open().hash(hasher);
                group.span_close().hash(hasher);
                group.stream().hash(hasher);
            }
            TokenTree::Ident(ident) => ident.to_string().hash(hasher),
            TokenTree::Punct(punct) => {
                punct.as_char().hash(hasher);
                mem::discriminant(&punct.spacing()).hash(hasher);
            }
            TokenTree::Literal(literal) => literal.to_string().hash(hasher),
        }
    }
}

impl HashExt for TokenStream {
    fn hash(&self, hasher: &mut impl Hasher) {
        for tree in self.clone() {
            1u8.hash(hasher);
            tree.hash(hasher);
        }
        0u8.hash(hasher);
    }
}

/// The last part of the name of a generated item, which makes this name unique.
///
/// Two structs that are generated by the same `macro_rules!` can consist of the same tokens,
/// and even `file`, `line`, and `column` can be the same. So `hash` covers the positions of all
/// tokens, because the tokens that the user has passed to the `macro_rules!` are at different
/// positions. If there are no such tokens, two structs in different crates still have different
/// hashes, because the hash also covers the name of the crate. In the same crate, `seq` counts
/// the items with the same hash.
pub struct UniqueId {
    name: Ident,
    hash: u64,
    seq: usize,
    file: String,
    line: usize,
    column: usize,
}

impl UniqueId {
    /// The environment variables with which cargo describes the crate that is being compiled.
    /// The library and the binary of a package usually only differ in the last one.
    const CRATE: [&str; 4] = [
        "CARGO_PKG_NAME",
        "CARGO_PKG_VERSION",
        "CARGO_CRATE_NAME",
        "CARGO_BIN_NAME",
    ];

    pub fn new(ident: &Ident, tokens: &TokenStream) -> Self {
        let hash = {
            let mut hasher = DefaultHasher::new();
            HashExt::hash(tokens, &mut hasher);
            HashExt::hash(&Span::call_site(), &mut hasher);
            for variable in Self::CRATE {
                env::var_os(variable).hash(&mut hasher);
            }
            hasher.finish()
        };
        let span = ident.span();
        let start = span.start();
        Self {
            name: ident.unraw(),
            hash,
            seq: *COUNTERS
                .lock()
                .unwrap()
                .entry(hash)
                .and_modify(|seq| *seq += 1)
                .or_insert(0),
            file: span.file(),
            line: start.line,
            column: start.column,
        }
    }
}

impl IdentFragment for UniqueId {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}__IN__{}__AT__L{}_C{}__{:016x}_{:x}",
            self.name,
            self.file
                .chars()
                .map(|c| if is_xid_continue(c) { c } else { '_' })
                .collect::<String>(),
            self.line,
            self.column,
            self.hash,
            self.seq
        )
    }
}

// endregion
