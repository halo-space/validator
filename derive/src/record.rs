// A named struct and a single enum arm share one field compiler. The
// difference is where a borrowed field comes from (member or pattern).
use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Span, TokenStream};
use quote::format_ident;
use syn::{Attribute, Fields, Ident, Path};

use super::Body;

use super::access::{collect_access, exposes_value_access};
use super::generate::{Target, build_checks};
use super::ident::canonical;
use super::names::{Metadata, Names};
use super::parse::rules;
use super::selection;
use super::types::field_kind;
use super::validate::reject_field_rules_inside_dive;

pub(super) struct Record {
    pub pattern: TokenStream,
    pub metadata: Metadata,
    pub declares: TokenStream,
    pub validate: TokenStream,
    pub access: TokenStream,
}

pub(super) fn named(
    crate_path: &TokenStream,
    name: &Ident,
    attrs: &[Attribute],
    fields: &Fields,
    callbacks: &[Path],
) -> syn::Result<Body> {
    let record = build(
        crate_path,
        &canonical(name),
        None,
        fields,
        callbacks,
        Names::new(crate_path, attrs, None, None)?,
    )?;
    let Record {
        metadata,
        declares,
        validate,
        access,
        ..
    } = record;
    let Metadata { table, keys, flat } = metadata;
    let collect = (!keys.is_empty()).then(|| quote! {
        fn __keys(&self, keys: &mut #crate_path::__private::Keys) -> ::core::result::Result<(), #crate_path::Error> {
            #keys
            ::core::result::Result::Ok(())
        }
    });
    let preflight = flat.then(|| {
        quote! {
            if !context.keys_registered() {
                validator.__check_keys(self)?;
            }
        }
    });
    Ok(Body {
        metadata: quote! {
            const __NAMES: #crate_path::__private::Names = #table;
            #collect
        },
        check: flat,
        declares: quote! { let (name, selector) = selector.field(); #declares },
        validate: quote! { #preflight #validate },
        access,
    })
}

pub(super) fn build(
    path: &TokenStream,
    ty: &str,
    variant: Option<&Ident>,
    fields: &Fields,
    callbacks: &[Path],
    mut names: Names<'_>,
) -> syn::Result<Record> {
    let members = fields
        .iter()
        .filter_map(|f| f.ident.as_ref())
        .map(|id| (canonical(id), id.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut requested = BTreeSet::new();
    let mut exposed = BTreeSet::new();
    let mut paths = BTreeMap::new();
    let mut checks = Vec::new();
    let mut declarations = Vec::new();
    let mut kinds = Vec::new();
    let mut bindings = Vec::new();
    let mut values = BTreeMap::new();

    for (i, field) in fields.iter().enumerate() {
        let name = field
            .ident
            .as_ref()
            .map(canonical)
            .unwrap_or_else(|| format!("[{i}]"));
        let (value, lookup) = if let Some(variant) = variant {
            let binding = format_ident!("__halo_field_{i}", span = Span::mixed_site());
            let member = field
                .ident
                .clone()
                .map(syn::Member::Named)
                .unwrap_or_else(|| syn::Member::Unnamed(i.into()));
            bindings.push(quote!(#member: #binding));
            let lookup = quote! {
                value.and_then(|record| match record {
                    Self::#variant { #member: #binding, .. } => ::core::option::Option::Some(#binding),
                    _ => ::core::option::Option::None,
                })
            };
            (quote!(#binding), lookup)
        } else {
            let id = field.ident.as_ref().expect("named struct");
            (quote!(&self.#id), quote!(value.map(|record| &record.#id)))
        };
        let rules = rules(&field.attrs)?;
        names.add(field, &name, &value, &rules, fields.len())?;
        let lookup = selection::access(path, &rules, &field.ty, lookup);
        declarations.push(quote!(#name => #lookup,));
        if exposes_value_access(&rules) {
            exposed.insert(name.clone());
        }
        collect_access(&rules, &members, &mut requested, &mut paths)?;
        reject_field_rules_inside_dive(&rules)?;
        if !callbacks.is_empty() {
            let kind = field_kind(&field.ty, value.clone(), path);
            kinds.push(quote!(#name => ::core::option::Option::Some(#kind),));
        }
        values.insert(name.clone(), value.clone());
        let target = quote!(#path::__private::FieldTarget::new(#name));
        let mut spec_index = 0;
        let generated = build_checks(
            rules,
            Target {
                value,
                execute: target.clone(),
                preflight: target,
                ty: &field.ty,
                type_only: false,
            },
            &mut spec_index,
            path,
        )?;
        let preflight = generated.preflight;
        let execute = generated.execute;
        checks.push(quote! {
            if context.includes(#name) {
                #(#preflight)*
                let mut skip_rest = false;
                #(#execute)*
            }
        });
    }
    let pattern = variant.map(|id| quote!(Self::#id { #(#bindings),* }));
    let mut access = Vec::new();
    for (name, value) in &values {
        if requested.contains(name) {
            access.push(quote! {
                #name => ::core::option::Option::Some(#path::__private::FieldRef::new(#name, #value)),
            });
        } else if exposed.contains(name) {
            access.push(quote! {
                #name => {
                    use #path::__private::Inspect as _;
                    #path::__private::Segment::new(#value).field_ref(#name)
                },
            });
        }
    }
    for (target, segments) in paths {
        let first = &values[&canonical(&segments[0])];
        let mut resolve = quote!(#path::__private::Segment::new(#first).resolve());
        for segment in &segments[1..] {
            resolve = quote!(#resolve.and_then(|value| #path::__private::Segment::new(&value.#segment).resolve()));
        }
        access.push(quote! {
            #target => {
                use #path::__private::Resolve as _;
                #resolve.map(|value| #path::__private::FieldRef::new(#target, value))
            },
        });
    }

    let callback = (!callbacks.is_empty()).then(|| quote! {
        let field_kind = |field: &::core::primitive::str| -> ::core::option::Option<#path::Kind> {
            let root = #path::__private::Selector::root(field);
            match root {
                #(#kinds)*
                _ => ::core::option::Option::None,
            }
        };
        #(
            if context.active() {
                let error_start = errors.len();
                let mut valid = validator.__valid(context, &mut errors, &field_kind);
                let (): () = #callbacks(self, &mut valid).await;
                valid.finish()?;
                validator.__retain_selected_struct_errors(&mut errors, error_start, context)?;
            }
        )*
    });
    Ok(Record {
        pattern: quote!(#pattern),
        metadata: names.finish(ty),
        declares: quote!(match name { #(#declarations)* _ => false }),
        validate: quote! { #(#checks)* #callback },
        access: quote!(match name { #(#access)* _ => ::core::option::Option::None }),
    })
}
