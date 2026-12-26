use std::collections::{BTreeMap, BTreeSet};

use super::ident::{canonical, member_name};
use super::model::{RuleAttr, Targets};

fn exposes_value_access(rules: &[RuleAttr]) -> bool {
    let has_nested = rules.iter().any(|rule| matches!(rule, RuleAttr::Nested));

    rules.iter().any(|rule| match rule {
        RuleAttr::Rule { name, .. } => !(has_nested && name == "required"),
        RuleAttr::Alias(_) => true,
        RuleAttr::FieldRule { .. } => true,
        RuleAttr::UniqueFields { .. } => false,
        RuleAttr::OmitEmpty => !has_nested,
        RuleAttr::Nested | RuleAttr::Dive(_) => false,
    })
}

pub(super) fn collect_access(
    rules: &[RuleAttr],
    current: &syn::Ident,
    field_members: &BTreeMap<String, syn::Ident>,
    access_fields: &mut BTreeSet<String>,
    access_paths: &mut BTreeMap<String, Vec<syn::Ident>>,
) -> syn::Result<()> {
    if exposes_value_access(rules) {
        access_fields.insert(canonical(current));
    }

    let add_sibling = |fields: &mut BTreeSet<String>, name: &str, target: &str| {
        if !field_members.contains_key(target) {
            return Err(syn::Error::new(
                proc_macro2::Span::call_site(),
                format!("validate rule '{name}' references unknown field '{target}'"),
            ));
        }
        fields.insert(target.to_owned());
        Ok(())
    };

    for rule in rules {
        let RuleAttr::FieldRule { name, targets } = rule else {
            continue;
        };
        match targets {
            Targets::Fields(fields) => {
                for field in fields {
                    add_sibling(access_fields, name, field)?;
                }
            }
            Targets::Conditions(pairs) => {
                for (field, _) in pairs {
                    add_sibling(access_fields, name, field)?;
                }
            }
            Targets::Path { target, .. } => {
                let mut segments = parse_field_path(name, target)?;
                let first_name = canonical(&segments[0]);
                let Some(first) = field_members.get(&first_name) else {
                    return Err(syn::Error::new(
                        proc_macro2::Span::call_site(),
                        format!(
                            "validate rule '{name}' references unknown field '{first_name}' in path '{target}'"
                        ),
                    ));
                };
                if segments.len() == 1 {
                    access_fields.insert(first_name);
                } else {
                    segments[0] = first.clone();
                    access_paths.entry(target.clone()).or_insert(segments);
                }
            }
        }
    }

    Ok(())
}

pub(super) fn parse_field_path(rule: &str, path: &str) -> syn::Result<Vec<syn::Ident>> {
    if path.is_empty() {
        return Err(invalid_field_path(rule, path));
    }

    path.split('.')
        .map(|segment| {
            if segment.is_empty() {
                return Err(invalid_field_path(rule, path));
            }

            let ident = member_name(segment).ok_or_else(|| invalid_field_path(rule, path))?;
            if canonical(&ident) != segment {
                return Err(invalid_field_path(rule, path));
            }
            Ok(ident)
        })
        .collect()
}

fn invalid_field_path(rule: &str, path: &str) -> syn::Error {
    syn::Error::new(
        proc_macro2::Span::call_site(),
        format!(
            "validate rule '{rule}' has invalid field path '{path}'; expected dot-separated Rust field identifiers"
        ),
    )
}
