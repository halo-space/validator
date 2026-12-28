use std::collections::HashMap;
use std::sync::Arc;

use super::model::{Action, Check, Group, Leaf, Mode, Step};
use crate::core::{Entry, Error, Expr, Params, RawParams, Registry, Signature, Spec};
use crate::rules::Read;

// Per compiled expression, including alternative branches and repeated uses.
const MAX_DEPTH: usize = 32;
const MAX_CHECKS: usize = 4096;

struct Compiled {
    group: Arc<Group>,
    checks: usize,
    depth: usize,
}

type Inspect<'a> = dyn FnMut(&str, &Signature, &Params, Read) -> Result<(), Error> + 'a;

#[derive(Default)]
struct Expansion<'a> {
    inspect: Option<&'a mut Inspect<'a>>,
    stack: Vec<String>,
    targets: Vec<String>,
    memo: HashMap<String, Compiled>,
    checks: usize,
    depth: usize,
}

impl Expansion<'_> {
    fn finish(self, mut group: Group) -> Group {
        group.targets = self.targets.into_boxed_slice();
        group
    }

    fn charge(&mut self, name: &str, checks: usize, depth: usize) -> Result<(), Error> {
        self.checks += checks;
        self.depth = self.depth.max(depth);
        if self.stack.len() + depth > MAX_DEPTH || self.checks > MAX_CHECKS {
            return Err(Error::InvalidRuleExpression {
                expression: name.to_owned(),
                reason: format!(
                    "rule expansion exceeds {MAX_DEPTH} alias levels or {MAX_CHECKS} checks"
                ),
            });
        }
        Ok(())
    }

    fn alias(
        &mut self,
        name: &str,
        exprs: &[Expr],
        registry: &Registry,
        mode: Mode,
    ) -> Result<Arc<Group>, Error> {
        if self.stack.iter().any(|a| a == name) {
            return Err(Error::RecursiveAlias {
                name: name.to_owned(),
            });
        }
        if let Some(cached) = self.memo.get(name) {
            let group = Arc::clone(&cached.group);
            self.charge(name, cached.checks, cached.depth)?;
            return Ok(group);
        }

        self.charge(name, 0, 1)?;
        let parent_depth = std::mem::take(&mut self.depth);
        let before = self.checks;
        self.stack.push(name.to_owned());
        let group = Arc::new(Group::build(exprs, registry, mode.alias(), self)?);
        self.stack.pop();
        let depth = self.depth + 1;
        self.depth = parent_depth.max(depth);
        self.memo.insert(
            name.to_owned(),
            Compiled {
                group: Arc::clone(&group),
                checks: self.checks - before,
                depth,
            },
        );
        Ok(group)
    }
}

impl Group {
    pub(crate) fn compile(exprs: &[Expr], registry: &Registry) -> Result<Self, Error> {
        Self::build(exprs, registry, Mode::Value, &mut Expansion::default())
    }

    pub(crate) fn compile_with_fields(
        exprs: &[Expr],
        registry: &Registry,
        items: bool,
        mut inspect: impl FnMut(&str, &Signature, &Params, Read) -> Result<(), Error>,
    ) -> Result<Self, Error> {
        let mode = if items {
            Mode::SchemaWithItems
        } else {
            Mode::Schema
        };
        // Schema paths are derived from the exact binding that will execute.
        let mut expansion = Expansion {
            inspect: Some(&mut inspect),
            ..Expansion::default()
        };
        let group = Self::build(exprs, registry, mode, &mut expansion)?;
        Ok(expansion.finish(group))
    }

    pub(crate) fn compile_spec(
        spec: &Spec,
        registry: &Registry,
        items: bool,
    ) -> Result<Self, Error> {
        let mode = if items {
            Mode::FieldsAndItems
        } else {
            Mode::Fields
        };
        let mut expansion = Expansion::default();
        let check = Self::build_check(spec.name(), spec.params(), registry, mode, &mut expansion)?;
        let mut steps = Vec::with_capacity(1);
        Self::append(&mut steps, check);
        Ok(expansion.finish(Self::new(steps)))
    }

    fn append(steps: &mut Vec<Step>, check: Check) {
        match check {
            Check::Direct(leaf) => steps.push(Step {
                display: None,
                action: Arc::new(Action::Single(leaf)),
            }),
            Check::Alias { name, group } => {
                let display = Arc::<str>::from(name);
                steps.extend(group.steps.iter().map(|step| Step {
                    display: Some(Arc::clone(&display)),
                    action: Arc::clone(&step.action),
                }));
            }
        }
    }

    fn build(
        exprs: &[Expr],
        registry: &Registry,
        mode: Mode,
        aliases: &mut Expansion<'_>,
    ) -> Result<Self, Error> {
        let mut steps = Vec::with_capacity(exprs.len().min(MAX_CHECKS));

        for expr in exprs {
            if let Some(spec) = expr.single() {
                Self::append(
                    &mut steps,
                    Self::build_check(spec.name(), spec.params(), registry, mode, aliases)?,
                );
                continue;
            }

            if let Some(alternatives) = expr.alternatives() {
                let checks = alternatives
                    .iter()
                    .map(|spec| {
                        Self::build_check(spec.name(), spec.params(), registry, mode, aliases)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let reason = alternatives
                    .iter()
                    .map(|spec| spec.name())
                    .collect::<Vec<_>>()
                    .join("|");
                steps.push(Step {
                    display: None,
                    action: Arc::new(Action::Any { checks, reason }),
                });
            }
        }

        Ok(Self::new(steps))
    }

    fn build_check(
        name: &str,
        params: &RawParams,
        registry: &Registry,
        mode: Mode,
        aliases: &mut Expansion<'_>,
    ) -> Result<Check, Error> {
        aliases.charge(name, 1, 0)?;
        if name == "omitempty" {
            Signature::none().bind(name, params)?;
            return Ok(Check::Direct(Leaf::OmitEmpty));
        }

        match registry.get(name) {
            Some(Entry::Rule(handler)) => {
                let signature = match mode {
                    Mode::Schema | Mode::SchemaWithItems => handler.schema_signature(),
                    _ => handler.metadata().signature(),
                };
                let params = signature.bind(name, params)?;
                if let Some(inspect) = &mut aliases.inspect {
                    inspect(name, &signature, &params, handler.read())?;
                }
                if signature.requires_fields() {
                    if !mode.fields() {
                        return Err(Error::MissingFieldContext {
                            name: name.to_owned(),
                        });
                    }
                    // Keep dependencies from every alias and alternative on the root plan.
                    aliases.targets.extend(
                        signature
                            .field_targets(&params)
                            .into_iter()
                            .map(str::to_owned),
                    );
                }
                if signature.requires_items(&params) && !mode.items() {
                    return Err(Error::MissingFieldContext {
                        name: name.to_owned(),
                    });
                }
                Ok(Check::Direct(Leaf::Rule {
                    name: name.to_owned(),
                    handler: handler.bind(&params)?,
                    params,
                }))
            }
            Some(Entry::Alias(exprs)) => {
                if !params.is_empty() {
                    return Err(Error::InvalidRuleExpression {
                        expression: name.to_owned(),
                        reason: "alias does not accept parameters".to_owned(),
                    });
                }
                let group = aliases.alias(name, exprs, registry, mode)?;
                Ok(Check::Alias {
                    name: name.to_owned(),
                    group,
                })
            }
            None => Err(Error::UnknownRule {
                name: name.to_owned(),
            }),
        }
    }
}
