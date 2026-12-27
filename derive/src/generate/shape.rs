use proc_macro2::TokenStream;
use syn::Type;

use crate::model::{RuleAttr, Targets};
use crate::types::{collection_kind, map_key};

pub(super) fn container(ty: &Type, rules: &[RuleAttr], path: &TokenStream) -> Option<TokenStream> {
    if !rules
        .iter()
        .any(|rule| matches!(rule, RuleAttr::Dive(_) | RuleAttr::UniqueFields { .. }))
    {
        return None;
    }
    collection_kind(ty, path).or_else(|| map_key(ty).map(|_| quote!(#path::Kind::Map)))
}

// Only rules that inspect presence or size can run on a structural view.
// Aliases, extensions and rules reading elements still require the real value.
pub(super) fn inputs(
    rule: &RuleAttr,
    nested: bool,
    kind: Option<&TokenStream>,
    input: &super::Target<'_>,
    path: &TokenStream,
) -> Option<(TokenStream, TokenStream)> {
    let value = &input.value;
    let condition = matches!(
        rule,
        RuleAttr::FieldRule {
            targets: Targets::Conditions(_) | Targets::Fields(_),
            ..
        }
    );
    let shape = if nested && condition {
        let present = if crate::types::is_option(input.ty) {
            quote!((#value).is_some())
        } else {
            quote!(true)
        };
        quote!(#path::__private::Shape::nested(#present))
    } else {
        let kind = kind?;
        if !condition
            && !matches!(rule, RuleAttr::Rule { name, .. } if matches!(name.as_str(),
            "required" | "isdefault" | "length" | "min" | "max" | "range" |
            "eq" | "ne" | "gt" | "gte" | "lt" | "lte"))
        {
            return None;
        }
        quote!(#path::__private::Shape::collection(#kind, (#value).len()))
    };
    let view = quote!(#path::__private::Segment::new(#value).view(&#shape));
    let sample = if input.type_only {
        // Preflight has no item yet. Only the collection kind is known.
        let kind = kind?;
        quote!(&#path::__private::Shape::collection(#kind, 0))
    } else {
        view.clone()
    };
    Some((view, sample))
}
