// Keep generated locals hygienic. Interpolated callback paths retain their caller spans.
macro_rules! quote {
    ($($tokens:tt)*) => {
        ::quote::quote_spanned!(::proc_macro2::Span::mixed_site()=> $($tokens)*)
    };
}

mod access;
mod crate_path;
mod generate;
mod ident;
mod model;
mod names;
mod parse;
mod selection;
mod types;
mod validate;

use proc_macro::TokenStream;
use std::collections::{BTreeMap, BTreeSet};
use syn::{Data, DeriveInput, Fields, LitStr, parse_macro_input};

use self::access::collect_access;
use self::crate_path::resolve;
use self::generate::{Target, build_checks};
use self::ident::canonical;
use self::parse::rules as parse_rules;
use self::types::field_kind;
use self::validate::reject_field_rules_inside_dive;

#[proc_macro_derive(Validate, attributes(validate, serde))]
pub fn derive_validate(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);

    match expand_validate(input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

fn expand_validate(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let crate_path = resolve()?;
    let DeriveInput {
        attrs,
        data,
        generics,
        ident: name,
        ..
    } = input;
    let type_name = canonical(&name);
    let struct_checks = parse_struct_checks(&attrs)?;
    let fields = match data {
        Data::Struct(data) => match data.fields {
            Fields::Named(fields) => fields.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    name,
                    "Validate can only be derived for structs with named fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                name,
                "Validate can only be derived for structs",
            ));
        }
    };
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let fields = fields.into_iter().collect::<Vec<_>>();
    let field_members = fields
        .iter()
        .filter_map(|field| field.ident.as_ref())
        .map(|ident| (canonical(ident), ident.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut access_fields = BTreeSet::new();
    let mut exposed = BTreeSet::new();
    let mut access_paths = BTreeMap::new();

    let mut names = names::Names::new(&crate_path, &attrs)?;
    let mut checks = Vec::new();
    let mut declarations = Vec::new();
    let mut access_arms = Vec::new();
    let kind_arms = fields
        .iter()
        .filter_map(|field| {
            let ident = field.ident.as_ref()?;
            let name = canonical(ident);
            let kind = field_kind(&field.ty, quote!(&self.#ident), &crate_path);
            Some(quote!(#name => ::core::option::Option::Some(#kind),))
        })
        .collect::<Vec<_>>();
    let kind_declaration = (!struct_checks.is_empty()).then(|| {
        quote! {
            let field_kind = |field: &::core::primitive::str| -> ::core::option::Option<#crate_path::Kind> {
                let root = field
                    .split(|character| ::core::matches!(character, '.' | '['))
                    .next()
                    .unwrap_or(field);
                match root {
                    #(#kind_arms)*
                    _ => ::core::option::Option::None,
                }
            };
        }
    });
    let struct_check_calls = struct_checks.iter().map(|check| {
        quote! {
            if context.active() {
                let error_start = errors.len();
                let mut valid = validator.__valid(#type_name, &mut errors, &field_kind);
                let (): () = #check(self, &mut valid).await;
                valid.finish()?;
                validator.__retain_selected_struct_errors(
                    &mut errors,
                    error_start,
                    context,
                )?;
            }
        }
    });

    for field in &fields {
        let Some(field_ident) = field.ident.as_ref() else {
            continue;
        };
        let field_name = canonical(field_ident);
        let rules = parse_rules(&field.attrs)?;
        names.add(field, &rules)?;
        let lookup = selection::access(
            &crate_path,
            &rules,
            &field.ty,
            quote!(value.map(|record| &record.#field_ident)),
        );
        declarations.push(quote! { #field_name => #lookup, });
        if access::exposes_value_access(&rules) {
            exposed.insert(field_name.clone());
        }
        collect_access(
            &rules,
            &field_members,
            &mut access_fields,
            &mut access_paths,
        )?;
        let target = quote! {
            #crate_path::__private::FieldTarget::new(
                #type_name,
                #field_name,
            )
        };
        reject_field_rules_inside_dive(&rules)?;
        let mut spec_index = 0;
        let field_checks = build_checks(
            rules,
            Target {
                value: quote!(&self.#field_ident),
                execute: target.clone(),
                preflight: target,
                ty: &field.ty,
                type_only: false,
            },
            &mut spec_index,
            &crate_path,
        )?;

        let preflight = field_checks.preflight;
        let execute = field_checks.execute;
        checks.push(quote! {
            if context.includes(#field_name) {
                #(#preflight)*
                let mut skip_rest = false;
                #(#execute)*
            }
        });
    }

    for field in &fields {
        let Some(field_ident) = field.ident.as_ref() else {
            continue;
        };
        let field_name = canonical(field_ident);
        if access_fields.contains(&field_name) {
            access_arms.push(quote! {
                #field_name => ::core::option::Option::Some(#crate_path::__private::FieldRef::new(#field_name, &self.#field_ident)),
            });
        } else if exposed.contains(&field_name) {
            // A declared target above requires Value. An implicitly exposed
            // field may only have enough information for a presence check.
            access_arms.push(quote! {
                #field_name => {
                    use #crate_path::__private::Inspect as _;
                    #crate_path::__private::Segment::new(&self.#field_ident).field_ref(#field_name)
                },
            });
        }
    }

    for (path, segments) in access_paths {
        let first = segments
            .first()
            .expect("validated field path must contain a segment");
        let mut resolve = quote! {
            #crate_path::__private::Segment::new(&self.#first).resolve()
        };
        for segment in &segments[1..] {
            resolve = quote! {
                #resolve.and_then(|value| {
                    #crate_path::__private::Segment::new(&value.#segment).resolve()
                })
            };
        }

        access_arms.push(quote! {
            #path => {
                use #crate_path::__private::Resolve as _;
                #resolve.map(|value| #crate_path::__private::FieldRef::new(#path, value))
            },
        });
    }

    let mut lifetime = "__validator".to_owned();
    while generics
        .lifetimes()
        .any(|param| param.lifetime.ident == lifetime.as_str())
    {
        lifetime.push('_');
    }
    let borrow = syn::Lifetime::new(&format!("'{lifetime}"), name.span());

    let (metadata, check, preflight) = names.generate(&name, !generics.params.is_empty());
    Ok(quote! {
        #check
        impl #impl_generics #crate_path::Validate for #name #ty_generics #where_clause {
            async fn validate(
                &self,
                validator: &#crate_path::Validator,
            ) -> ::core::result::Result<(), #crate_path::Error> {
                validator.__run(self, validator.__context()).await
            }
        }

        impl #impl_generics #crate_path::__private::Selective for #name #ty_generics #where_clause {
            #metadata

            fn __declares(
                value: ::core::option::Option<&Self>,
                selector: #crate_path::__private::Selector<'_>,
            ) -> ::core::primitive::bool {
                let (name, selector) = selector.field();
                match name {
                    #(#declarations)*
                    _ => false,
                }
            }

            async fn __validate_with_context(
                &self,
                validator: &#crate_path::Validator,
                context: &#crate_path::__private::Context<'_>,
            ) -> ::core::result::Result<(), #crate_path::Error> {
                #preflight
                let mut errors = ::std::vec::Vec::new();

                #(#checks)*
                #kind_declaration
                #(#struct_check_calls)*

                if errors.is_empty() {
                    ::core::result::Result::Ok(())
                } else {
                    ::core::result::Result::Err(#crate_path::Error::failed(errors))
                }
            }
        }

        impl #impl_generics #crate_path::__private::Access for #name #ty_generics #where_clause {
            fn field<#borrow>(
                &#borrow self,
                name: &#borrow ::core::primitive::str,
            ) -> ::core::option::Option<#crate_path::__private::FieldRef<#borrow>> {
                match name {
                    #(#access_arms)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

fn parse_struct_checks(attrs: &[syn::Attribute]) -> syn::Result<Vec<syn::Path>> {
    let mut checks = Vec::new();

    for attr in attrs {
        if !attr.path().is_ident("validate") {
            continue;
        }

        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("check") {
                let value = meta.value()?;
                let check: LitStr = value.parse()?;
                checks.push(check.parse()?);
                return Ok(());
            }

            Err(meta.error("unsupported struct-level validate attribute"))
        })?;
    }

    Ok(checks)
}
