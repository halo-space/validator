use proc_macro2::TokenStream;
use syn::Type;

use super::model::{DiveAttr, RuleAttr};
use super::types::{collection_item, is_option, map_key, map_value};

// Generated access follows only nested/dive declarations. The runtime owns
// selector syntax and bounds checks. No rule or callback runs during lookup.
pub(super) fn access(
    crate_path: &TokenStream,
    rules: &[RuleAttr],
    ty: &Type,
    value: TokenStream,
) -> TokenStream {
    let branches = rules.iter().filter_map(|rule| match rule {
        RuleAttr::Nested if is_option(ty) => Some(quote! {
            selector.nested((#value).and_then(|v| v.as_ref()))
        }),
        RuleAttr::Nested => Some(quote! { selector.nested(#value) }),
        RuleAttr::Dive(DiveAttr::Values(rules)) => {
            let inner = access(crate_path,
                rules,
                collection_item(ty)?,
                quote!(::core::option::Option::Some(item)),
            );
            Some(quote! {
                (#value).is_some_and(|items| selector.index(items, |item, selector| #inner))
            })
        }
        RuleAttr::Dive(DiveAttr::Map { keys, values }) => {
            let key = access(crate_path,
                keys,
                map_key(ty)?,
                quote!(::core::option::Option::Some(key)),
            );
            let entry = access(crate_path,
                values,
                map_value(ty)?,
                quote!(::core::option::Option::Some(entry)),
            );
            Some(quote! {
                (#value).is_some_and(|map| {
                    use #crate_path::__private::Select as _;
                    let entries = #crate_path::__private::Map(map).select(selector.keys(), map.iter());
                    selector.entry(entries, |key, entry, selector| #key || #entry)
                })
            })
        }
        _ => None,
    });
    quote! { selector.done() #(|| #branches)* }
}
