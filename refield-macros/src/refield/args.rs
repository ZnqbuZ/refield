use darling::FromMeta;
use darling::util::{Override, SpannedValue};
use syn::parse::{Parse, ParseStream};
use syn::{Expr, Meta, Result, Token, TypePath};

use super::common::{Bounded, reread};

/// The value of a default. In parentheses, it is written as a closure without parameters, such
/// as `|| make_port()`, because it is evaluated each time that the default is used.
#[derive(Debug)]
pub struct Thunk(pub Expr);

impl Parse for Thunk {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        input.parse::<Token![||]>()?;
        input.parse().map(Self)
    }
}

impl From<Expr> for Thunk {
    fn from(value: Expr) -> Self {
        Self(value)
    }
}

#[derive(Debug, Default, FromMeta)]
pub struct StructArgs {
    /// Whether a field without a `ref` of its own stores a reference to the field of the
    /// source.
    #[darling(rename = "ref", default)]
    pub r#ref: bool,
}

#[derive(Debug, Default, FromMeta)]
pub struct AliasArgs {
    /// The schema of the alias. It is needed if the aliased type does not name a struct, such
    /// as `<T as Trait>::Assoc`.
    #[darling(
        rename = "as",
        default,
        with = |meta: &Meta| reread(&meta.require_name_value()?.value).map(Some)
    )]
    pub r#as: Option<TypePath>,
}

#[derive(Debug, Default, FromMeta)]
pub struct FieldArgs {
    /// Whether the field stores a reference to the field of the source. Without this, the
    /// struct decides.
    #[darling(rename = "ref")]
    pub r#ref: Option<bool>,
    /// `default`, `default = value`, or `default(where T: Trait || value)`. The `where` clause
    /// contains the bounds that the value needs and the struct does not have.
    pub default: Option<SpannedValue<Override<Bounded<Thunk>>>>,
}
