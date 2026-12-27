use darling::FromMeta;
use darling::util::{Override, SpannedValue};
use syn::parse::{Parse, ParseStream};
use syn::{Expr, Meta, Path, Result, Token};

use super::common::{Bounded, reread};

/// The value of a default, which is evaluated each time that it is used: `|| value`.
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
    /// Whether the fields that do not say it read the source by reference.
    #[darling(rename = "ref", default)]
    pub r#ref: bool,
}

#[derive(Debug, Default, FromMeta)]
pub struct AliasArgs {
    #[darling(
        rename = "as",
        default,
        with = |meta: &Meta| reread(&meta.require_name_value()?.value).map(Some)
    )]
    pub r#as: Option<Path>,
}

#[derive(Debug, Default, FromMeta)]
pub struct FieldArgs {
    /// Whether to read the source by reference.
    #[darling(rename = "ref")]
    pub r#ref: Option<bool>,
    /// Written as `default = value`, or as `default(where T: Trait || value)` if it needs more
    /// than the struct promises.
    pub default: Option<SpannedValue<Override<Bounded<Thunk>>>>,
}
