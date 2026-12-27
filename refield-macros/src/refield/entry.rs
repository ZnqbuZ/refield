use proc_macro2::Ident;
use quote::ToTokens;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{Attribute, Error, FieldValue, Result, Token, parse2};

use super::common::{ToStringExt, fill, split, ungroup};
use super::schema::Schema;

/// An entry of the body that writes a field, or with `for<X>` every field that fits.
pub struct Entry {
    /// The `X` of `for<X> new_X: raw.old_X`.
    pub var: Option<Ident>,
    pub field: FieldValue,
}

impl Entry {
    /// The fields that the entry writes: its own, or with `for<X>` one for each name in
    /// `schema` that fits, except for the ones that `is_written` by an entry of their own.
    ///
    /// Such an entry means what it would mean written out for every field. Only
    /// identifiers are filled in, each on its own, so all tokens keep their spans.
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
        for target in &schema.fields {
            let name = target.target.to_string();
            let Some(capture) = name
                .strip_prefix(prefix)
                .and_then(|name| name.strip_suffix(suffix))
                .filter(|capture| !capture.is_empty())
            else {
                continue;
            };
            fits = true;
            if !is_written(&name) {
                fields.push(parse2(fill(field.to_token_stream(), &var, capture)?)?);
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
        field.expr = ungroup(field.expr);
        Ok(Self { var, field })
    }
}
