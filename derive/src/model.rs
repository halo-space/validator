#[derive(Clone, Debug)]
pub(super) enum RuleAttr {
    Rule {
        name: String,
        params: Vec<ParamAttr>,
    },
    Alias(String),
    FieldRule {
        name: String,
        targets: Targets,
    },
    UniqueFields {
        paths: Vec<ItemPath>,
    },
    OmitEmpty,
    Nested,
    Dive(DiveAttr),
}

#[derive(Clone, Debug)]
pub(super) struct ItemPath {
    pub(super) name: String,
    pub(super) segments: Vec<syn::Ident>,
}

#[derive(Clone, Debug)]
pub(super) enum ParamAttr {
    Positional(String),
    Named(String, String),
}

// The target path is independent of the parameter name chosen by the rule.
#[derive(Clone, Debug)]
pub(super) enum Targets {
    Path { parameter: String, target: String },
    Fields(Vec<String>),
    Conditions(Vec<(String, String)>),
}

#[derive(Clone, Debug)]
pub(super) enum DiveAttr {
    Values(Vec<RuleAttr>),
    Map {
        keys: Vec<RuleAttr>,
        values: Vec<RuleAttr>,
    },
}

#[derive(Default)]
pub(super) struct GeneratedChecks {
    pub(super) preflight: Vec<proc_macro2::TokenStream>,
    pub(super) execute: Vec<proc_macro2::TokenStream>,
}
