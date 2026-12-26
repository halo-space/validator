use std::sync::{Arc, OnceLock};

use crate::core::{Access, Items, Kind, Namespace, Params, Value};
use crate::target::FieldTarget;

pub(crate) struct FieldMeta<'a> {
    pub(crate) target: FieldTarget<'a>,
    pub(crate) namespace: OnceLock<Namespace>,
}

impl<'a> FieldMeta<'a> {
    pub(super) fn new(target: FieldTarget<'a>) -> Self {
        Self {
            target,
            namespace: OnceLock::new(),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Scope<'a> {
    pub(super) access: Option<&'a dyn Access>,
    pub(super) items: Option<&'a dyn Items>,
}

#[derive(Clone)]
pub(crate) struct Group {
    pub(super) steps: Vec<Step>,
    pub(super) prepared: Option<OnceLock<Kind>>,
}

// Ordinary aliases share the bound actions and only replace the display name.
// An alias inside an alternative retains a group boundary for local failures.
#[derive(Clone)]
pub(super) struct Step {
    pub(super) display: Option<Arc<str>>,
    pub(super) action: Arc<Action>,
}

pub(super) enum Action {
    Single(Leaf),
    Any { checks: Vec<Check>, reason: String },
}

pub(super) enum Check {
    Direct(Leaf),
    Alias { name: String, group: Arc<Group> },
}

pub(super) enum Leaf {
    Rule {
        name: String,
        params: Params,
        handler: crate::rules::Handler,
    },
    OmitEmpty,
}

impl Leaf {
    fn reusable(&self) -> bool {
        !matches!(
            self,
            Self::Rule {
                handler: crate::rules::Handler::Erased(_),
                ..
            }
        )
    }
}

impl Group {
    pub(crate) fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub(super) fn new(steps: Vec<Step>) -> Self {
        // Only concrete built-ins depend solely on the bound parameters and
        // declared kind. Extensions can observe siblings, time and call order.
        let reusable = steps.iter().all(|step| match step.action.as_ref() {
            Action::Single(leaf) => leaf.reusable(),
            Action::Any { checks, .. } => checks.iter().all(|check| match check {
                Check::Direct(leaf) => leaf.reusable(),
                Check::Alias { group, .. } => group.prepared.is_some(),
            }),
        });
        Self {
            steps,
            prepared: reusable.then(OnceLock::new),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Mode {
    Value,
    Fields,
    FieldsWithAliases,
    FieldsAndItems,
    FieldsAndItemsWithAliases,
}

impl Mode {
    pub(super) const fn fields(self) -> bool {
        !matches!(self, Self::Value)
    }
    pub(super) const fn items(self) -> bool {
        matches!(self, Self::FieldsAndItems | Self::FieldsAndItemsWithAliases)
    }
    pub(super) const fn alias(self) -> Self {
        match self {
            Self::FieldsWithAliases | Self::FieldsAndItemsWithAliases => self,
            Self::Value | Self::Fields | Self::FieldsAndItems => Self::Value,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Flow {
    Continue,
    Stop,
}

pub(super) enum CheckOutput {
    Pass,
    Fail,
    Stop,
}

pub(super) struct TypeValue {
    pub(super) kind: Kind,
}

impl Value for TypeValue {
    fn kind(&self) -> Kind {
        self.kind
    }
    fn required(&self) -> bool {
        false
    }
}
