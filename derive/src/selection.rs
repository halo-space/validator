use proc_macro2::TokenStream;
use quote::quote;
use syn::Type;

use super::model::{DiveAttr, RuleAttr};
use super::types::{collection_item, is_option, map_key, map_value};

// Generated access follows only nested/dive declarations. The runtime owns
// selector syntax and bounds checks. No rule or callback runs during lookup.
pub(super) fn access(rules: &[RuleAttr], ty: &Type, value: TokenStream) -> TokenStream {
    let branches = rules.iter().filter_map(|rule| match rule {
        RuleAttr::Nested if is_option(ty) => Some(quote! {
            selector.nested((#value).and_then(|v| v.as_ref()))
        }),
        RuleAttr::Nested => Some(quote! { selector.nested(#value) }),
        RuleAttr::Dive(DiveAttr::Values(rules)) => {
            let inner = access(
                rules,
                collection_item(ty)?,
                quote!(::core::option::Option::Some(item)),
            );
            Some(quote! {
                (#value).is_some_and(|items| selector.index(items, |item, selector| #inner))
            })
        }
        RuleAttr::Dive(DiveAttr::Map { keys, values }) => {
            let key = access(
                keys,
                map_key(ty)?,
                quote!(::core::option::Option::Some(key)),
            );
            let entry = access(
                values,
                map_value(ty)?,
                quote!(::core::option::Option::Some(entry)),
            );
            Some(quote! {
                (#value).is_some_and(|map| selector.entry(map.iter(), |key, entry, selector| {
                    #key || #entry
                }))
            })
        }
        _ => None,
    });
    quote! { selector.done() #(|| #branches)* }
}
