use proc_macro2::Ident;
use quote::ToTokens;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{Attribute, Error, FieldValue, Result, Token, parse2};

use super::common::{ToStringExt, replace, split};
use super::schema::{FieldIr, Schema};

/// An entry in the body of a construction: `field: value`, or `for<X> new_X: raw.old_X`, which
/// writes every field with a name that fits.
pub struct Entry {
    /// The `X` in `for<X> new_X: raw.old_X`.
    pub var: Option<Ident>,
    pub field: FieldValue,
}

impl Entry {
    /// Returns the fields that the entry writes. Without `for`, this is only the field in the
    /// entry. With `for<X>`, it is every field in `schema` with a name that fits, except for
    /// the names for which `is_written` returns `true`, because these fields have an entry of
    /// their own.
    ///
    /// If the schema has the field `new_host`, the entry `for<X> new_X: raw.old_X` returns
    /// `new_host: raw.old_host`. All tokens keep their spans, so an error in one of the fields
    /// points to the entry that the user has written.
    pub fn fields(
        &self,
        schema: &Schema,
        is_written: impl Fn(&str) -> bool,
    ) -> Result<Vec<FieldValue>> {
        let Self { var, field } = self;
        let Some(var) = var else {
            return Ok(vec![field.clone()]);
        };
        let var = var.unraw().to_string();
        let pattern = field.member.to_string();
        let [prefix, suffix] = split(&pattern, &var)[..] else {
            return Err(Error::new_spanned(
                &field.member,
                format!(
                    "the name of the field must contain `{var}` once, as a whole word between `_`"
                ),
            ));
        };

        let mut fits = false;
        let mut fields = Vec::new();
        for FieldIr { member, .. } in &schema.fields {
            let name = member.to_string();
            let Some(capture) = name
                .strip_prefix(prefix)
                .and_then(|name| name.strip_suffix(suffix))
                .filter(|capture| !capture.is_empty())
            else {
                continue;
            };
            fits = true;
            if !is_written(&name) {
                fields.push(parse2(replace(field.to_token_stream(), &var, capture)?)?);
            }
        }
        if !fits {
            return Err(Error::new_spanned(
                &field.member,
                format!("the struct has no field that fits `{pattern}`"),
            ));
        }
        Ok(fields)
    }
}

impl Parse for Entry {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let attrs = input.call(Attribute::parse_outer)?;
        let var = if input.peek(Token![for]) {
            input.parse::<Token![for]>()?;
            input.parse::<Token![<]>()?;
            let var = input.parse()?;
            input.parse::<Token![>]>()?;
            Some(var)
        } else {
            None
        };
        let mut field = input.parse::<FieldValue>()?;
        if let Some(attr) = field.attrs.first() {
            return Err(Error::new_spanned(
                attr,
                "attributes must be written in front of `for`",
            ));
        }
        field.attrs = attrs;
        Ok(Self { var, field })
    }
}
