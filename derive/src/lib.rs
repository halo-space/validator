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
mod record;
mod selection;
mod types;
mod validate;
mod variant;

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use syn::{Data, DeriveInput, Fields, LitStr, parse_macro_input};

use self::crate_path::resolve;

struct Body {
    metadata: Tokens,
    check: bool,
    declares: Tokens,
    validate: Tokens,
    access: Tokens,
}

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
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let callbacks = parse_struct_checks(&attrs)?;
    let Body {
        metadata,
        check,
        declares,
        validate,
        access,
    } = match data {
        Data::Struct(data) if matches!(data.fields, Fields::Named(_)) => {
            record::named(&crate_path, &name, &attrs, &data.fields, &callbacks)?
        }
        Data::Enum(data) => variant::build(&crate_path, &name, &attrs, data, &callbacks)?,
        _ => {
            return Err(syn::Error::new_spanned(
                name,
                "Validate requires a struct with named fields or an enum",
            ));
        }
    };
    let check = (check && generics.params.is_empty()).then(|| {
        quote! {
            const _: () = <#name as #crate_path::__private::Selective>::__NAMES.check();
        }
    });
    let mut lifetime = "__validator".to_owned();
    while generics
        .lifetimes()
        .any(|param| param.lifetime.ident == lifetime.as_str())
    {
        lifetime.push('_');
    }
    let borrow = syn::Lifetime::new(&format!("'{lifetime}"), name.span());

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
                #declares
            }

            async fn __validate_with_context(
                &self,
                validator: &#crate_path::Validator,
                context: &#crate_path::__private::Context<'_>,
            ) -> ::core::result::Result<(), #crate_path::Error> {
                let mut errors = ::std::vec::Vec::new();

                #validate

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
                #access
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
