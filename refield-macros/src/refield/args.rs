use darling::FromMeta;
use darling::util::{Override, SpannedValue};
use syn::parse::{Parse, ParseStream};
use syn::{Expr, Meta, Path, Result, WhereClause};

use super::common::{reread, ungroup};

/// The argument written as `default = ...`, or as `default(where T: Trait { ... })`
/// if it needs more than the struct promises.
#[derive(Debug)]
pub struct Default {
    pub where_clause: Option<WhereClause>,
    pub value: Expr,
}

/// Reads the form in parentheses.
impl Parse for Default {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        Ok(Self {
            where_clause: Some(input.parse()?),
            // Only a block can be told apart from the end of the clause.
            value: ungroup(Expr::Block(input.parse()?)),
        })
    }
}

impl FromMeta for Default {
    fn from_meta(meta: &Meta) -> darling::Result<Self> {
        match meta {
            Meta::List(list) => Ok(list.parse_args()?),
            Meta::NameValue(value) => Ok(Self {
                where_clause: None,
                value: ungroup(value.value.clone()),
            }),
            Meta::Path(_) => Err(darling::Error::unsupported_format("word")),
        }
        .map_err(|error| error.with_span(meta))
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
    pub default: Option<SpannedValue<Override<Default>>>,
}
