use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use syn::{Attribute, Expr, Field, Lit, LitStr, Meta, Token, Type, punctuated::Punctuated};

use super::model::{DiveAttr, RuleAttr};
use super::types::{collection_item, first_type_argument, is_option, map_key, map_value};

#[derive(Default)]
pub(super) struct Options {
    pub rename: Option<LitStr>,
    pub tag: Option<LitStr>,
    pub content: Option<LitStr>,
    pub untagged: bool,
    flatten: bool,
    pub skip: bool,
    conditional: bool,
}

impl Options {
    pub fn parse(attrs: &[Attribute], key: &str) -> syn::Result<Self> {
        let mut options = Self::default();
        let parse = Punctuated::<Meta, Token![,]>::parse_terminated;
        for attr in attrs.iter().filter(|a| a.path().is_ident("serde")) {
            for meta in attr.parse_args_with(parse)? {
                if meta.path().is_ident(key) {
                    if let Meta::List(list) = meta {
                        for part in list.parse_args_with(parse)? {
                            if part.path().is_ident("serialize") {
                                Self::set(&mut options.rename, &part)?;
                            }
                        }
                    } else {
                        Self::set(&mut options.rename, &meta)?;
                    }
                } else if meta.path().is_ident("tag") {
                    Self::set(&mut options.tag, &meta)?;
                } else if meta.path().is_ident("content") {
                    Self::set(&mut options.content, &meta)?;
                } else if meta.path().is_ident("untagged") {
                    options.untagged = true;
                } else if meta.path().is_ident("skip_serializing_if") {
                    options.conditional = true;
                } else if meta.path().is_ident("flatten") {
                    options.flatten = true;
                } else if meta.path().is_ident("skip") || meta.path().is_ident("skip_serializing") {
                    options.skip = true;
                }
            }
        }
        Ok(options)
    }

    fn set(target: &mut Option<LitStr>, meta: &Meta) -> syn::Result<()> {
        let Expr::Lit(expr) = &meta.require_name_value()?.value else {
            return Err(syn::Error::new_spanned(meta, "expected a string literal"));
        };
        let Lit::Str(name) = &expr.lit else {
            return Err(syn::Error::new_spanned(meta, "expected a string literal"));
        };
        if target.replace(name.clone()).is_some() {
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

// Static fallback for callback paths beyond the active traversal. A
// function pointer breaks the metadata cycle for recursive collections.
fn child<'a>(rules: &[RuleAttr], ty: &'a Type) -> Option<&'a Type> {
    rules.iter().find_map(|rule| match rule {
        RuleAttr::Nested => Some(inner(ty)),
        RuleAttr::Dive(DiveAttr::Values(rules)) => child(rules, collection_item(ty)?),
        RuleAttr::Dive(DiveAttr::Map { keys, values }) => {
            // A parent callback cannot specify which side of a map it
            // means. Never apply the value's renames to the key or vice versa.
            match (child(keys, map_key(ty)?), child(values, map_value(ty)?)) {
                (Some(_), Some(_)) => None,
                (key, value) => key.or(value),
            }
        }
        _ => None,
    })
}

pub(super) struct Names<'a> {
    path: &'a TokenStream,
    case: Option<LitStr>,
    seen: BTreeMap<String, proc_macro2::Span>,
    tag: Option<String>,
    entries: BTreeMap<String, TokenStream>,
    keys: Vec<TokenStream>,
    mapped: bool,
    flat: bool,
    position: Option<usize>,
}

impl<'a> Names<'a> {
    pub fn new(
        path: &'a TokenStream,
        attrs: &[Attribute],
        default: Option<&LitStr>,
        tag: Option<&LitStr>,
    ) -> syn::Result<Self> {
        let options = Options::parse(attrs, "rename_all")?;
        let case = options.rename.or_else(|| default.cloned());
        // An enum's tag is registered by Keys::variant or Names::payload.
        // A tagged struct must supply its own tag to a flattening parent.
        let mut seen = BTreeMap::new();
        let mut keys = Vec::new();
        if let Some(name) = options.tag {
            seen.insert(name.value(), name.span());
            keys.push(quote!(keys.tag(#name)?;));
        }
        if let Some(style) = &case {
            rename("", style)?;
        }
        Ok(Self {
            path,
            mapped: case.is_some(),
            case,
            tag: tag.map(LitStr::value),
            seen,
            entries: BTreeMap::new(),
            keys,
            flat: false,
            position: Some(0),
        })
    }

    pub fn add(
        &mut self,
        field: &Field,
        rust: &str,
        value: &TokenStream,
        rules: &[RuleAttr],
        count: usize,
    ) -> syn::Result<()> {
        let path = self.path;
        let opts = Options::parse(&field.attrs, "rename")?;
        let nested = child(rules, &field.ty);
        let next = match nested {
            Some(ty) => {
                quote!(::core::option::Option::Some(<#ty as #path::__private::Selective>::__names))
            }
            None => quote!(::core::option::Option::None),
        };
        // Do not execute a serialization predicate during validation.
        // Positions after a conditional omission are not statically known.
        if field.ident.is_none() && opts.conditional {
            self.position = None;
        }
        let key = if opts.skip {
            quote!(#path::__private::Key::Skip)
        } else if field.ident.is_none() {
            if opts.flatten {
                return Err(syn::Error::new_spanned(
                    field,
                    "flatten requires a named field",
                ));
            }
            if count == 1 && self.position.is_some() {
                // An inline newtype shares its object's keys with the tag
                // or with a parent that flattens this enum.
                self.collect(field, value, rules, true);
                self.flat = self.tag.is_some() && !self.keys.is_empty();
            }
            match &mut self.position {
                None => quote!(#path::__private::Key::Skip),
                Some(_) if count == 1 => {
                    quote!(#path::__private::Key::Slot(::core::option::Option::None))
                }
                Some(position) => {
                    let index = format!("[{position}]");
                    *position += 1;
                    quote!(#path::__private::Key::Slot(::core::option::Option::Some(#index)))
                }
            }
        } else if opts.flatten {
            self.mapped = true;
            self.flat = true;
            let entries = self.collect(field, value, rules, false);
            quote!(#path::__private::Key::Flat(#entries))
        } else {
            let ident = field.ident.as_ref().expect("named field");
            let wire = if let Some(literal) = &opts.rename {
                self.mapped = true;
                literal.value()
            } else if let Some(case) = &self.case {
                rename(rust, case)?
            } else {
                rust.to_owned()
            };
            if self.tag.as_ref() == Some(&wire) {
                return Err(syn::Error::new(
                    ident.span(),
                    format!("serialized field {wire:?} conflicts with enum tag"),
                ));
            }
            if let Some(previous) = self.seen.insert(wire.clone(), ident.span()) {
                let mut error = syn::Error::new(
                    ident.span(),
                    format!("duplicate serialized field name {wire:?}"),
                );
                error.combine(syn::Error::new(previous, "first mapped here"));
                return Err(error);
            }
            quote!(#path::__private::Key::Field(#wire))
        };
        self.entries.insert(
            rust.to_owned(),
            quote! {
                #path::__private::Entry { rust: #rust, key: #key, child: #next }
            },
        );
        Ok(())
    }

    fn collect(
        &mut self,
        field: &Field,
        value: &TokenStream,
        rules: &[RuleAttr],
        inline: bool,
    ) -> TokenStream {
        let path = self.path;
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
            if inline {
                (quote!(&[]), quote!(keys.record(value)?;))
            } else {
                (
                    quote!(<#ty as #path::__private::Selective>::__NAMES.entries),
                    quote!(<#ty as #path::__private::Selective>::__keys(value, keys)?;),
                )
            }
        } else {
            // Opaque flattened fields do not acquire a new trait bound.
            return quote!(&[]);
        };
        self.keys.push(if is_option(&field.ty) {
            quote!(if let ::core::option::Option::Some(value) = #value { #collect })
        } else {
            quote!({ let value = #value; #collect })
        });
        entries
    }

    pub fn finish(self, ty: &str) -> Metadata {
        let Self {
            path,
            entries,
            keys,
            mapped,
            flat,
            ..
        } = self;
        let entries = entries.into_values();
        Metadata {
            table: quote!(#path::__private::Names {
                ty: #ty,
                entries: &[#(#entries),*],
                mapped: #mapped,
            }),
            keys: quote!(#(#keys)*),
            flat,
        }
    }
}

pub(super) struct Metadata {
    pub table: TokenStream,
    pub keys: TokenStream,
    pub flat: bool,
}
