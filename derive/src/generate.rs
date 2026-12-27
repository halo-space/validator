mod shape;

use proc_macro2::TokenStream;
use quote::format_ident;
use syn::Type;

use super::model::{DiveAttr, GeneratedChecks, ParamAttr, RuleAttr, Targets};
use super::types::{collection_item, collection_kind, is_option, map_key, map_value};

pub(super) struct Target<'a> {
    pub value: TokenStream,
    pub execute: TokenStream,
    pub preflight: TokenStream,
    pub ty: &'a Type,
    pub type_only: bool,
}

pub(super) fn build_checks(
    rules: Vec<RuleAttr>,
    input: Target<'_>,
    spec_index: &mut usize,
    crate_path: &TokenStream,
) -> syn::Result<GeneratedChecks> {
    let value = &input.value;
    let target = &input.execute;
    let preflight_target = &input.preflight;
    let value_type = input.ty;
    let type_only = input.type_only;
    let has_nested = rules.iter().any(|rule| matches!(rule, RuleAttr::Nested));
    let container = shape::container(value_type, &rules, crate_path);
    let is_option = is_option(value_type);
    let is_nested_option = has_nested && is_option;
    let mut checks = GeneratedChecks::default();
    let mut item_specs = Vec::new();

    for rule in rules {
        match rule {
            RuleAttr::Rule { name, .. } if has_nested && name == "required" => {
                if is_option {
                    checks.execute.push(quote! {
                        if !skip_rest {
                            validator.__validate_required_option(
                                &mut errors,
                                #target,
                                #value,
                                context,
                            )?;
                        }
                    });
                }
            }
            RuleAttr::Rule { ref name, .. }
            | RuleAttr::FieldRule { ref name, .. }
            | RuleAttr::Alias(ref name) => {
                let inserts = match &rule {
                    RuleAttr::Rule { params, .. } => build_params(params),
                    RuleAttr::FieldRule { targets, .. } => match targets {
                        Targets::Path { parameter, target } => vec![quote! {
                            params.named(#parameter, #target);
                        }],
                        Targets::Fields(fields) => vec![quote! {
                            params.named_list("fields", ::std::vec![#(#fields.to_owned()),*]);
                        }],
                        Targets::Conditions(pairs) => pairs
                            .iter()
                            .map(|(field, value)| {
                                quote! {
                                    params.named(#field, #value);
                                }
                            })
                            .collect(),
                    },
                    _ => Vec::new(),
                };
                let spec = next_ident("spec", spec_index);
                let (value, validate) = if let Some((view, sample)) =
                    shape::inputs(&rule, has_nested, container.as_ref(), &input, crate_path)
                {
                    checks
                        .preflight
                        .push(quote!(use #crate_path::__private::Inspect as _;));
                    let validate =
                        build_preflight(value_type, false, preflight_target, &sample, &spec);
                    (view, validate)
                } else {
                    if type_only {
                        item_specs.push(spec.clone());
                    }
                    let validate =
                        build_preflight(value_type, type_only, preflight_target, value, &spec);
                    (value.clone(), validate)
                };
                let raw = literal_spec(crate_path, name, quote!(#(#inserts)*));
                checks.preflight.push(quote! {
                    let #spec = #raw;
                    #validate
                });
                checks.execute.push(quote! {{
                    if !skip_rest {
                        if validator.__validate_spec(
                            &mut errors,
                            #target,
                            #value,
                            &#spec,
                            context,
                            self,
                        ).await? {
                            skip_rest = true;
                        }
                    }
                }});
            }
            RuleAttr::UniqueFields { paths } => {
                let Some(kind) = collection_kind(value_type, crate_path) else {
                    return Err(syn::Error::new(
                        proc_macro2::Span::call_site(),
                        "parameterized unique requires a Vec, array, or slice field",
                    ));
                };
                let spec = next_ident("spec", spec_index);
                let projection = next_ident("projection", spec_index);
                let names = paths
                    .iter()
                    .map(|path| path.name.as_str())
                    .collect::<Vec<_>>();
                let arms = paths.iter().map(|path| {
                    let name = &path.name;
                    let segments = &path.segments;
                    if segments.len() == 1 {
                        let member = &segments[0];
                        return quote! {
                            #name => ::core::option::Option::Some(&item.#member as &dyn #crate_path::Value),
                        };
                    }

                    let first = &segments[0];
                    let terminal = segments
                        .last()
                        .expect("item path must contain a terminal segment");
                    let mut resolve = quote! {
                        #crate_path::__private::Segment::new(&item.#first).resolve()
                    };
                    for segment in &segments[1..segments.len() - 1] {
                        resolve = quote! {
                            #resolve.and_then(|value| {
                                #crate_path::__private::Segment::new(&value.#segment).resolve()
                            })
                        };
                    }

                    quote! {
                        #name => {
                            use #crate_path::__private::Resolve as _;
                            #resolve.map(|value| &value.#terminal as &dyn #crate_path::Value)
                        },
                    }
                });
                let raw =
                    literal_spec(crate_path, "unique", quote!(#(params.positional(#names);)*));
                checks.preflight.push(quote! {
                    let #projection = #crate_path::__private::Projection::new(
                        &(#value)[..],
                        &[#(#names),*],
                        #kind,
                        |item, field| match field {
                            #(#arms)*
                            _ => ::core::option::Option::None,
                        },
                    );
                    let #spec = validator.__validate_item_params(
                        #preflight_target,
                        #raw,
                        context,
                        self,
                        &#projection,
                    ).await?;
                });
                checks.execute.push(quote! {{
                    if !skip_rest {
                        if validator.__validate_items(
                            &mut errors,
                            #target,
                            &#spec,
                            context,
                            self,
                            &#projection,
                        ).await? {
                            skip_rest = true;
                        }
                    }
                }});
            }
            RuleAttr::OmitEmpty => {
                if is_nested_option {
                    checks.execute.push(quote! {
                        if !skip_rest && (#value).is_none() {
                            skip_rest = true;
                        }
                    });
                } else if container.is_some() {
                    checks.execute.push(quote! {
                        if !skip_rest && (#value).is_empty() {
                            skip_rest = true;
                        }
                    });
                } else if !has_nested {
                    checks.execute.push(quote! {
                        if !skip_rest && validator.__skip_empty(#value) {
                            skip_rest = true;
                        }
                    });
                }
            }
            RuleAttr::Nested => {
                if is_option {
                    checks.execute.push(quote! {
                        if !skip_rest || (#value).is_none() {
                            validator.__validate_nested_option(
                                &mut errors,
                                #target,
                                #value,
                                context,
                            ).await?;
                        }
                    });
                } else {
                    checks.execute.push(quote! {
                        if !skip_rest {
                            validator.__validate_nested(
                                &mut errors,
                                #target,
                                #value,
                                context,
                            ).await?;
                        }
                    });
                }
            }
            RuleAttr::Dive(dive) => match dive {
                DiveAttr::Values(rules) => {
                    let nested = rules.iter().any(|r| matches!(r, RuleAttr::Nested));
                    let item_type = collection_item(value_type).ok_or_else(|| {
                        syn::Error::new_spanned(
                            value_type,
                            "dive requires a Vec, array, or slice field",
                        )
                    })?;
                    let element_checks = build_checks(
                        rules,
                        Target {
                            value: quote!(item),
                            execute: quote!(item_target),
                            preflight: quote!(#crate_path::__private::Path::default().index(#preflight_target, 0)),
                            ty: item_type,
                            type_only: true,
                        },
                        spec_index,
                        crate_path,
                    )?;
                    let GeneratedChecks { preflight, execute } = element_checks;
                    checks.preflight.extend(preflight);

                    checks.execute.push(collection(
                        crate_path,
                        nested,
                        value,
                        quote! {
                            let mut path = #crate_path::__private::Path::default();
                            for (index, item) in context.items((#target).field_name(), &(#value)[..]) {
                                let item_target = path.index(#target, index);
                                if context.includes(item_target.field_name()) {
                                    let mut skip_rest = false;
                                    #(#execute)*
                                }
                            }
                        },
                    ));
                }
                DiveAttr::Map { keys, values } => {
                    let nested = keys
                        .iter()
                        .chain(&values)
                        .any(|r| matches!(r, RuleAttr::Nested));
                    let key_type = map_key(value_type).ok_or_else(|| {
                        syn::Error::new_spanned(
                            value_type,
                            "map dive requires a HashMap or BTreeMap",
                        )
                    })?;
                    let value_type = map_value(value_type).expect("map key and value coexist");
                    let key_checks = build_checks(
                        keys,
                        Target {
                            value: quote!(key),
                            execute: quote!(entry_target),
                            preflight: quote!(#preflight_target),
                            ty: key_type,
                            type_only: true,
                        },
                        spec_index,
                        crate_path,
                    )?;
                    let value_checks = build_checks(
                        values,
                        Target {
                            value: quote!(value),
                            execute: quote!(entry_target),
                            preflight: quote!(#preflight_target),
                            ty: value_type,
                            type_only: true,
                        },
                        spec_index,
                        crate_path,
                    )?;
                    let GeneratedChecks {
                        preflight: key_preflight,
                        execute: key_execute,
                    } = key_checks;
                    let GeneratedChecks {
                        preflight: value_preflight,
                        execute: value_execute,
                    } = value_checks;
                    checks.preflight.extend(key_preflight);
                    checks.preflight.extend(value_preflight);

                    checks.execute.push(collection(
                        crate_path,
                        nested,
                        value,
                        quote! {
                            let mut path = #crate_path::__private::Path::default();
                            use #crate_path::__private::Select as _;
                            let entries = #crate_path::__private::Map(#value)
                                .select(context.keys((#target).field_name()), (#value).iter());
                            for (key, value) in entries {
                                let entry_target = path.key(#target, key);
                                if context.includes(entry_target.field_name()) {
                                    {
                                        let mut skip_rest = false;
                                        #(#key_execute)*
                                    }
                                    {
                                        let mut skip_rest = false;
                                        #(#value_execute)*
                                    }
                                }
                            }
                        },
                    ));
                }
            },
        }
    }

    // Only the direct rules of this collection level belong to this item.
    // Nested dives prepare their own selected items as they are visited.
    if !item_specs.is_empty() {
        checks.execute.insert(
            0,
            quote! {
                validator.__prepare_item(#target, #value, &[#(&#item_specs),*], context, self)?;
            },
        );
    }
    Ok(checks)
}

// A recursive collection needs indirection, but its elements run sequentially.
// A single pinned loop can reuse the same future storage for every element.
fn collection(
    crate_path: &TokenStream,
    nested: bool,
    value: &TokenStream,
    body: TokenStream,
) -> TokenStream {
    if nested {
        quote! {
            if !skip_rest && !(#value).is_empty() {
                ::std::boxed::Box::pin(async {
                    #body
                    ::std::result::Result::<(), #crate_path::Error>::Ok(())
                }).await?;
            }
        }
    } else {
        quote! { if !skip_rest { #body } }
    }
}

// Only literal syntax is shared. Rule binding and parameter checks still
// belong to the current validator and must run against the current value.
fn literal_spec(crate_path: &TokenStream, name: &str, inserts: TokenStream) -> TokenStream {
    quote! {{
        static SPEC: ::std::sync::OnceLock<#crate_path::__private::Spec> = ::std::sync::OnceLock::new();
        SPEC.get_or_init(|| {
            let mut params = #crate_path::__private::RawParams::new();
            #inserts
            #crate_path::__private::Spec::with_params(#name, params)
        })
    }}
}

fn build_preflight(
    value_type: &Type,
    type_only: bool,
    target: &proc_macro2::TokenStream,
    value: &proc_macro2::TokenStream,
    spec: &syn::Ident,
) -> proc_macro2::TokenStream {
    if type_only {
        quote! {
            let #spec = validator.__validate_type_params::<#value_type, _>(
                #target,
                #spec,
                context,
                self,
            ).await?;
        }
    } else {
        quote! {
            let #spec = validator.__validate_params(
                #target,
                #value,
                #spec,
                context,
                self,
            ).await?;
        }
    }
}

fn next_ident(prefix: &str, index: &mut usize) -> syn::Ident {
    let ident = format_ident!(
        "__validator_{prefix}_{}",
        *index,
        span = proc_macro2::Span::mixed_site()
    );
    *index += 1;
    ident
}

fn build_params(params: &[ParamAttr]) -> Vec<proc_macro2::TokenStream> {
    params
        .iter()
        .map(|param| match param {
            ParamAttr::Positional(value) => quote! {
                params.positional(#value);
            },
            ParamAttr::Named(name, value) => quote! {
                params.named(#name, #value);
            },
        })
        .collect()
}
