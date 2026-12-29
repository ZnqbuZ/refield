//! What does not depend on what the macros of this crate do.
//!
//! `optionize` has such a file as well. What is in both files is the same, so change it
//! in both. It only depends on `NAME` from the parent module, which is the name of the
//! attribute that configures the macros, and for [`carry`] on the macros `Prepare` and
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

// Tokens written by this macro only borrow the location of `$span`, so
// diagnostics still point at the user's code. They keep the macro's context:
// they follow this crate's edition whatever the caller's is, and lints treat
// them as generated code. Interpolated user tokens keep their own spans.
macro_rules! qs {
    ($span:expr => $($tt:tt)*) => {
        ::quote::quote_spanned! { ::proc_macro2::Span::mixed_site().located_at($span) => $($tt)* }
    };
}

pub(crate) use qs;

/// Parses the fields of `Self` one after another. `Self` is what one macro of this crate
/// passes to another, such as `(vis: Visibility), ident: Ident, [body: Body]`: a field in
/// delimiters is everything in them.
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

/// Collects errors, so a single pass reports all of them.
///
/// The counterpart of darling's `Accumulator` for syn's errors. Converted to
/// darling's, they would lose the end of their span and all but the first
/// message.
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

    /// The value of `result`, or `None` once its error is collected.
    pub fn handle<T>(&mut self, result: std::result::Result<T, impl Into<Error>>) -> Option<T> {
        result.map_err(|error| self.push(error)).ok()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// `value`, unless an error was collected.
    pub fn finish_with<T>(self, value: T) -> Result<T> {
        match self.0 {
            Some(errors) => Err(errors),
            None => Ok(value),
        }
    }
}

/// Read an expression again with the grammar that is expected in its place.
pub fn reread<Parsed: Parse>(expr: &Expr) -> darling::Result<Parsed> {
    match expr {
        // A fragment of a `macro_rules!` arrives in an invisible group.
        Expr::Group(group) => reread(&group.expr),
        _ => Ok(parse2(expr.to_token_stream())?),
    }
}

/// Code that may need more than its item promises: `where T: Trait code`.
#[derive(Debug)]
pub struct Bounded<Code> {
    pub bounds: Vec<WherePredicate>,
    pub code: Code,
}

impl<Code: Parse> Parse for Bounded<Code> {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut bounds = Vec::new();
        if input.parse::<Option<Token![where]>>()?.is_some() {
            // The code begins where no other bound does.
            while input.fork().parse::<WherePredicate>().is_ok() {
                bounds.push(input.parse()?);
                if input.parse::<Option<Token![,]>>()?.is_none() {
                    break;
                }
            }
        }
        let code = input.parse()?;
        // On a line of its own, the code ends in a comma like any last argument.
        input.parse::<Option<Token![,]>>()?;
        Ok(Self { bounds, code })
    }
}

/// Written as `key = code`, or as `key(where T: Trait code)` with bounds.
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

/// Read the arguments of an attribute macro.
///
/// The ones next to an invalid argument still say what they say: what needs them would
/// only fail as well.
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

/// What the attributes among `attrs` that configure the macros of this crate say together.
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

/// Keep only the attributes `keep` accepts, on the item and its members.
///
/// Bodies are left alone: an item declared inside one keeps the attributes of
/// its own derives.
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

/// `item` with `attrs`, in which `$crate` is this crate if it has the hygiene of [`qs!`].
///
/// Only a `macro_rules!` can write `$crate`, so there is one next to the item. It names
/// the crate that wrote it, not the one that the item is in, which may not even know a
/// path to this one.
pub fn attributed(attrs: &TokenStream, item: &TokenStream) -> TokenStream {
    qs! { Span::call_site() =>
        macro_rules! __refield_attributed {
            ($($item:tt)*) => { #attrs $($item)* };
        }
        __refield_attributed! { #item }
    }
}

/// A carrier: the input of a derive, inside which `rustc` applies the attributes
/// that the user wrote before `Prepare` sees it.
///
/// The statement `carried` is never type checked: `discard` removes the carrier.
/// `Prepare` receives its `name` as well.
pub fn carry(name: &Ident, carried: &TokenStream) -> TokenStream {
    attributed(
        &qs! { Span::call_site() => #[derive($crate::Prepare)] #[$crate::discard] },
        &quote! { struct #name([(); { #carried 0 }]); },
    )
}

/// The name and the statement that [`carry`] put into a carrier.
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

/// Whether an item with `attrs` is marked `#[deprecated]`.
///
/// Only the path's last segment is compared, so renamed imports of `deprecated`
/// from `core` cannot hide it; a procedural macro that injects the attribute
/// downstream is still invisible here, which conservatively means no `allow`.
pub fn is_deprecated(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "deprecated")
    })
}

/// The lint levels among `attrs`, for what is generated from the item: like the
/// built-in derives, a helper keeps what the user says about its field.
///
/// The item itself fulfills an `expect`, so that only allows the lint here, and
/// under `forbid` the generated code could not allow the lints that it has to.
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

/// Whether `expr` is a name, or a field of one.
///
/// It can be repeated, because that runs nothing that the user wrote. Any
/// operation, such as a call, `*`, or an index, may run code, and which one does
/// cannot be told from the syntax.
pub fn is_name(expr: &Expr) -> bool {
    match expr {
        Expr::Path(_) => true,
        Expr::Field(field) => is_name(&field.base),
        Expr::Paren(paren) => is_name(&paren.expr),
        Expr::Group(group) => is_name(&group.expr),
        _ => false,
    }
}

/// Whether `expr` is a `const { ... }` block, in whatever parentheses or braces.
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

/// Turn an expression into the body of a generated method.
///
/// The statements of an unlabelled block are spliced into the method body
/// instead of the block itself, which would otherwise nest one block inside
/// another and trip `unused_braces`.
///
/// Any other expression is printed as the statement that it becomes. One that starts
/// with a block, such as `match value { ... } + 1`, would end there, so `syn` puts
/// parentheses around that.
pub fn block(expr: &Expr) -> TokenStream {
    match expr {
        Expr::Block(block) if block.attrs.is_empty() && block.label.is_none() => {
            let stmts = &block.block.stmts;
            quote! { #(#stmts)* }
        }
        _ => Stmt::Expr(expr.clone(), None).into_token_stream(),
    }
}

/// The name or the number that `text` is. A keyword becomes a raw identifier.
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

/// What is left of `name` around `var`, wherever it is a whole word between `_`.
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

/// Put `text` in place of `var` in every identifier in `tokens`, wherever [`split`] finds it.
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

/// The member that the field at `index` is in a literal.
pub fn member(field: &Field, index: usize) -> Member {
    match &field.ident {
        // Always raw: a name that is no keyword in the edition of the struct
        // may be one where the literal is, or the other way round.
        Some(ident) => Member::Named(Ident::new_raw(&ident.unraw().to_string(), ident.span())),
        None => Member::Unnamed(Index {
            index: index as u32,
            span: field.ty.span(),
        }),
    }
}

/// `to_string` for syntax that does not implement `Display`: what messages and
/// generated names call it, without the `r#` of raw identifiers.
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

/// The first segment before the final one that carries generic arguments, which
/// makes `path` the name of an associated type.
pub fn associated(path: &Path) -> Option<&PathSegment> {
    path.segments
        .iter()
        .take(path.segments.len().saturating_sub(1))
        .find(|segment| !segment.arguments.is_none())
}

/// `path` without the generic arguments of its final segment, such as the path of a
/// macro with the name of the type.
pub fn bare(path: &Path) -> Path {
    let mut path = path.clone();
    if let Some(last) = path.segments.last_mut() {
        last.arguments = PathArguments::None;
    }
    path
}

/// Add the turbofish `::<>` that generic arguments need in expression
/// position.
///
/// Only segments after a qualified path's `as` boundary are touched: the
/// `Type<T>` inside `<Type<T> as Trait>` is type syntax and must stay as is.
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

/// A hash of syntax together with its position.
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

/// The end of a generated name that nothing else shares: no other item, and no other
/// macro call.
///
/// The hash covers every token together with its position. Items generated by
/// one `macro_rules!` definition have the same call site and may read exactly
/// the same, so only the positions of the tokens that the caller passed tell
/// them apart. If the caller passed none, only the crate does. `seq` cannot
/// replace either: it starts over in every crate.
pub struct UniqueId {
    name: Ident,
    hash: u64,
    seq: usize,
    file: String,
    line: usize,
    column: usize,
}

impl UniqueId {
    /// What cargo says about the crate that is being compiled. By default, the
    /// library and the binary of a package only differ in the last one.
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
