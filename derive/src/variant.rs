use proc_macro2::TokenStream;
use std::collections::BTreeMap;
use syn::{Attribute, DataEnum, Fields, Ident, LitStr, Path};

use super::ident::canonical;
use super::names::{Metadata, Names, Options};
use super::record::{self, Record};
use super::{Body, parse_struct_checks};

fn rename(name: &str, case: &LitStr) -> syn::Result<String> {
    let case_name = case.value();
    Ok(match case_name.as_str() {
        "PascalCase" => name.to_owned(),
        "lowercase" => name.to_ascii_lowercase(),
        "UPPERCASE" => name.to_ascii_uppercase(),
        "camelCase" => {
            let mut result = name.to_owned();
            if let Some(first) = result.get_mut(..1) {
                first.make_ascii_lowercase();
            }
            result
        }
        "snake_case" | "SCREAMING_SNAKE_CASE" | "kebab-case" | "SCREAMING-KEBAB-CASE" => {
            let separator = if case_name.contains('-') { '-' } else { '_' };
            let mut result = String::new();
            for (i, ch) in name.chars().enumerate() {
                if i > 0 && ch.is_uppercase() {
                    result.push(separator);
                }
                result.push(ch.to_ascii_lowercase());
            }
            if case_name.starts_with("SCREAMING") {
                result.make_ascii_uppercase();
            }
            result
        }
        _ => {
            return Err(syn::Error::new_spanned(
                case,
                "unsupported Serde rename_all style",
            ));
        }
    })
}

fn optional(value: Option<&str>) -> TokenStream {
    match value {
        Some(value) => quote!(::core::option::Option::Some(#value)),
        None => quote!(::core::option::Option::None),
    }
}

pub(super) fn build(
    path: &TokenStream,
    ty: &Ident,
    attrs: &[Attribute],
    data: DataEnum,
    callbacks: &[Path],
) -> syn::Result<Body> {
    let type_name = canonical(ty);
    let container = Options::parse(attrs, "rename_all")?;
    let cases = Options::parse(attrs, "rename_all_fields")?.rename;
    if data.variants.is_empty() {
        return Err(syn::Error::new_spanned(
            ty,
            "Validate requires at least one variant",
        ));
    }
    if let Some(case) = &container.rename {
        rename("", case)?;
    }
    if container.untagged && container.tag.is_some() {
        return Err(syn::Error::new_spanned(
            ty,
            "untagged cannot be combined with tag",
        ));
    }
    if let Some(content) = &container.content {
        let Some(tag) = &container.tag else {
            return Err(syn::Error::new_spanned(content, "content requires a tag"));
        };
        if tag.value() == content.value() {
            return Err(syn::Error::new_spanned(
                content,
                "tag and content must be distinct",
            ));
        }
    }
    let mut seen = BTreeMap::new();
    let mut entries = BTreeMap::new();
    let mut validation = Vec::new();
    let mut declarations = Vec::new();
    let mut accesses = Vec::new();
    let mut registration = Vec::new();
    let mut check = false;

    for variant in &data.variants {
        let id = &variant.ident;
        let name = canonical(id);
        let options = Options::parse(&variant.attrs, "rename")?;
        let untagged = container.untagged || options.untagged;
        let tag = container.tag.as_ref().filter(|_| !untagged);
        let internal = tag.filter(|_| container.content.is_none());
        if internal.is_some()
            && matches!(&variant.fields, Fields::Unnamed(f) if f.unnamed.len() > 1)
        {
            return Err(syn::Error::new_spanned(
                id,
                "internally tagged enums cannot contain tuple variants",
            ));
        }
        let wire = if let Some(literal) = &options.rename {
            literal.value()
        } else if let Some(case) = &container.rename {
            rename(&name, case)?
        } else {
            name.clone()
        };
        if !untagged
            && !options.skip
            && let Some(previous) = seen.insert(wire.clone(), id.span())
        {
            let mut error = syn::Error::new(
                id.span(),
                format!("duplicate serialized variant name {wire:?}"),
            );
            error.combine(syn::Error::new(previous, "first mapped here"));
            return Err(error);
        }

        let names = Names::new(path, &variant.attrs, cases.as_ref(), internal)?;
        let mut arm_checks = parse_struct_checks(&variant.attrs)?;
        arm_checks.extend_from_slice(callbacks);
        let Record {
            pattern,
            metadata,
            declares,
            validate,
            access,
        } = record::build(
            path,
            &format!("{type_name}.{name}"),
            Some(id),
            &variant.fields,
            &arm_checks,
            names,
        )?;
        let Metadata { table, keys, flat } = metadata;
        check |= flat;
        let content = container.content.as_ref().map(LitStr::value);
        let wrapper = if untagged {
            None
        } else if tag.is_some() {
            // Adjacent unit variants only emit the tag. Empty named and
            // tuple payloads still emit the content key with {} or [].
            content
                .as_deref()
                .filter(|_| !matches!(variant.fields, Fields::Unit))
        } else {
            Some(wire.as_str())
        };
        let wrapper = optional(wrapper);
        let tag = optional(tag.map(LitStr::value).as_deref());
        let skip = options.skip;
        entries.insert(
            name.clone(),
            quote! {
                #path::__private::Entry {
                    rust: #name,
                    key: #path::__private::Key::Variant(&#path::__private::Variant {
                        wrapper: #wrapper, tag: #tag, fields: #table, skip: #skip,
                    }),
                    child: ::core::option::Option::None,
                }
            },
        );
        let table = quote!(<Self as #path::__private::Selective>::__names());
        let preflight = flat.then(|| {
            quote! {
                const { <Self as #path::__private::Selective>::__NAMES.check() }
                if let ::core::option::Option::Some(keys) = &mut #table.payload(#name, context.keys_registered())? {
                    #keys
                }
            }
        });
        validation.push(quote! {
            #pattern => {
                if context.includes(#name) {
                    #preflight
                    let context = &context.variant(#name);
                    #validate
                }
            }
        });
        registration.push(quote! {
            #pattern => {
                if keys.variant(#table, #name)? {
                    #keys
                }
            }
        });
        accesses.push(quote!(#pattern => #access,));
        declarations.push(quote! {
            (#name, ::core::option::Option::Some(Self::#id { .. }) | ::core::option::Option::None) => {
                selector.done() || selector.member().is_some_and(|(name, selector)| #declares)
            }
        });
    }

    let entries = entries.into_values();
    Ok(Body {
        metadata: quote! {
            const __NAMES: #path::__private::Names = #path::__private::Names {
                ty: #type_name,
                entries: &[#(#entries),*],
                mapped: true,
            };

            fn __keys(&self, keys: &mut #path::__private::Keys) -> ::core::result::Result<(), #path::Error> {
                match self { #(#registration)* }
                ::core::result::Result::Ok(())
            }
        },
        check,
        validate: quote!(match self { #(#validation)* }),
        declares: quote! {
            let (variant, selector) = selector.field();
            match (variant, value) {
                #(#declarations)*
                _ => false,
            }
        },
        access: quote!(match self { #(#accesses)* }),
    })
}
