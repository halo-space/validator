use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use syn::{Attribute, Expr, Field, Lit, LitStr, Meta, Token, Type, punctuated::Punctuated};

use super::ident::canonical;
use super::model::{DiveAttr, RuleAttr};
use super::types::{collection_item, first_type_argument, is_option, map_key, map_value};

#[derive(Default)]
struct Options {
    rename: Option<LitStr>,
    flatten: bool,
    skip: bool,
}

impl Options {
    fn parse(attrs: &[Attribute], key: &str) -> syn::Result<Self> {
        let mut options = Self::default();
        let parse = Punctuated::<Meta, Token![,]>::parse_terminated;
        for attr in attrs.iter().filter(|a| a.path().is_ident("serde")) {
            for meta in attr.parse_args_with(parse)? {
                if meta.path().is_ident(key) {
                    if let Meta::List(list) = meta {
                        for part in list.parse_args_with(parse)? {
                            if part.path().is_ident("serialize") {
                                options.set(&part)?;
                            }
                        }
                    } else {
                        options.set(&meta)?;
                    }
                } else if meta.path().is_ident("flatten") {
                    options.flatten = true;
                } else if meta.path().is_ident("skip") || meta.path().is_ident("skip_serializing") {
                    options.skip = true;
                }
            }
        }
        Ok(options)
    }

    fn set(&mut self, meta: &Meta) -> syn::Result<()> {
        let Expr::Lit(expr) = &meta.require_name_value()?.value else {
            return Err(syn::Error::new_spanned(meta, "expected a string literal"));
        };
        let Lit::Str(name) = &expr.lit else {
            return Err(syn::Error::new_spanned(meta, "expected a string literal"));
        };
        if self.rename.replace(name.clone()).is_some() {
            return Err(syn::Error::new_spanned(
                meta,
                "duplicate Serde serialization name",
            ));
        }
        Ok(())
    }
}

// Serde applies different casing rules to named fields and enum variants.
fn rename(name: &str, case: &LitStr) -> syn::Result<String> {
    let style = case.value();
    Ok(match style.as_str() {
        "lowercase" | "snake_case" => name.to_owned(),
        "UPPERCASE" | "SCREAMING_SNAKE_CASE" => name.to_ascii_uppercase(),
        "kebab-case" => name.replace('_', "-"),
        "SCREAMING-KEBAB-CASE" => name.to_ascii_uppercase().replace('_', "-"),
        "PascalCase" | "camelCase" => {
            let mut output = String::new();
            let mut upper = true;
            for ch in name.chars() {
                if ch == '_' {
                    upper = true;
                } else {
                    output.push(if output.is_empty() && style == "camelCase" {
                        ch.to_ascii_lowercase()
                    } else if upper {
                        ch.to_ascii_uppercase()
                    } else {
                        ch
                    });
                    upper = false;
                }
            }
            output
        }
        _ => {
            return Err(syn::Error::new_spanned(
                case,
                "unsupported Serde rename_all style",
            ));
        }
    })
}

fn inner(ty: &Type) -> &Type {
    if is_option(ty)
        && let Type::Path(path) = ty
    {
        return first_type_argument(path.path.segments.last().unwrap()).unwrap_or(ty);
    }
    ty
}

// Only descend into types already used by generated validation. A function
// pointer breaks the metadata cycle for recursive collections such as Vec<Self>.
fn child<'a>(rules: &[RuleAttr], ty: &'a Type) -> Option<&'a Type> {
    rules.iter().find_map(|rule| match rule {
        RuleAttr::Nested => Some(inner(ty)),
        RuleAttr::Dive(DiveAttr::Values(rules)) => child(rules, collection_item(ty)?),
        RuleAttr::Dive(DiveAttr::Map { keys, values }) => {
            child(values, map_value(ty)?).or_else(|| child(keys, map_key(ty)?))
        }
        _ => None,
    })
}

pub(super) struct Names<'a> {
    path: &'a TokenStream,
    case: Option<LitStr>,
    seen: BTreeMap<String, &'a syn::Ident>,
    entries: BTreeMap<String, TokenStream>,
    keys: Vec<TokenStream>,
    mapped: bool,
    flat: bool,
}

impl<'a> Names<'a> {
    pub fn new(path: &'a TokenStream, attrs: &[Attribute]) -> syn::Result<Self> {
        let case = Options::parse(attrs, "rename_all")?.rename;
        if let Some(style) = &case {
            rename("", style)?;
        }
        Ok(Self {
            path,
            mapped: case.is_some(),
            case,
            seen: BTreeMap::new(),
            entries: BTreeMap::new(),
            keys: Vec::new(),
            flat: false,
        })
    }

    pub fn add(&mut self, field: &'a Field, rules: &[RuleAttr]) -> syn::Result<()> {
        let path = self.path;
        let ident = field.ident.as_ref().expect("named field");
        let rust = canonical(ident);
        let opts = Options::parse(&field.attrs, "rename")?;
        let nested = child(rules, &field.ty);
        let next = match nested {
            Some(ty) => {
                quote!(::core::option::Option::Some(<#ty as #path::__private::Selective>::__names))
            }
            None => quote!(::core::option::Option::None),
        };
        let key = if opts.skip {
            quote!(#path::__private::Key::Skip)
        } else if opts.flatten {
            self.mapped = true;
            self.flat = true;
            let ty = inner(&field.ty);
            let (entries, collect) = if map_value(ty).is_some() {
                (
                    quote!(&[]),
                    quote! {
                        use #path::__private::Flatten as _;
                        #path::__private::Map(value).register(keys)?;
                    },
                )
            } else if rules.iter().any(|r| matches!(r, RuleAttr::Nested)) {
                (
                    quote!(<#ty as #path::__private::Selective>::__NAMES.entries),
                    quote!(<#ty as #path::__private::Selective>::__keys(value, keys)?;),
                )
            } else {
                // Opaque flattened fields do not acquire a new trait bound.
                (quote!(&[]), TokenStream::new())
            };
            if !collect.is_empty() {
                self.keys.push(if is_option(&field.ty) {
                    quote!(if let ::core::option::Option::Some(value) = &self.#ident { #collect })
                } else {
                    quote!({ let value = &self.#ident; #collect })
                });
            }
            quote!(#path::__private::Key::Flat(#entries))
        } else {
            let wire = if let Some(literal) = &opts.rename {
                self.mapped = true;
                literal.value()
            } else if let Some(case) = &self.case {
                rename(&rust, case)?
            } else {
                rust.clone()
            };
            if let Some(previous) = self.seen.insert(wire.clone(), ident) {
                let mut error = syn::Error::new(
                    ident.span(),
                    format!("duplicate serialized field name {wire:?}"),
                );
                error.combine(syn::Error::new(previous.span(), "first mapped here"));
                return Err(error);
            }
            quote!(#path::__private::Key::Field(#wire))
        };
        self.entries.insert(
            rust.clone(),
            quote! {
                #path::__private::Entry { rust: #rust, key: #key, child: #next }
            },
        );
        Ok(())
    }

    pub fn generate(
        self,
        ty: &syn::Ident,
        generic: bool,
    ) -> (TokenStream, TokenStream, TokenStream) {
        let Self {
            path,
            entries,
            keys,
            mapped,
            flat,
            ..
        } = self;
        let check = (flat && !generic).then(|| {
            quote! {
                const _: () = <#ty as #path::__private::Selective>::__NAMES.check();
            }
        });
        let collect = (!keys.is_empty()).then(|| quote! {
            fn __keys(&self, keys: &mut #path::__private::Keys) -> ::core::result::Result<(), #path::Error> {
                #(#keys)*
                ::core::result::Result::Ok(())
            }
        });
        let entries = entries.into_values();
        let type_name = canonical(ty);
        let metadata = quote! {
            const __NAMES: #path::__private::Names = #path::__private::Names {
                ty: #type_name,
                entries: &[#(#entries),*],
                mapped: #mapped,
            };
            #collect
        };
        let preflight = flat.then(|| quote!(validator.__check_keys(self)?;));
        (metadata, quote!(#check), quote!(#preflight))
    }
}
