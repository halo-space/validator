use std::future::Future;
use std::pin::Pin;

mod access;
mod cache;
mod context;
mod error;
mod field;
mod group;
mod names;
mod namespace;
mod params;
mod raw_params;
mod registry;
mod selection;
mod signature;
mod spec;
mod value;

pub use access::{Access, FieldRef};
#[doc(hidden)]
pub use access::{Inspect, Item, ItemVisitor, Items, Projection, Resolve, Segment, Shape};
#[doc(hidden)]
pub use context::Context;
pub(crate) use context::{MAX_DEPTH, Request};
pub use error::{Error, FieldError};
pub use field::Field;
pub use names::{Entry as NameEntry, Flatten, Key, Keys, Names, Variant};
pub use namespace::Namespace;
pub use params::{Param, Params};
pub use signature::Signature;
pub use value::{FloatKind, IntKind, Kind, Number, UintKind, Value};

pub(crate) use cache::{CAPACITY, Cache, Cached, Local};
pub(crate) use field::FieldParts;
pub(crate) use group::{Flow, Group};
pub(crate) use raw_params::RawParam;
#[doc(hidden)]
pub use raw_params::RawParams;
pub(crate) use registry::{Entry, Registry, validate_name};
pub(crate) use selection::{Fields, Paths, Selection};
#[doc(hidden)]
pub use selection::{Map, Select, Selector};
#[doc(hidden)]
pub use spec::Spec;
pub(crate) use spec::{Expr, parse_expression};

/// A validation rule that can inspect one [`Field`] and its bound parameters.
pub trait Rule: Send + Sync {
    /// Declares the parameters and field context accepted by this rule.
    fn signature(&self) -> Signature {
        Signature::none()
    }

    /// Validates parameter semantics without deciding whether field data passes.
    /// This stage may run once during compilation. [Field::context] always
    /// returns `None` here. Read request data only inside [Rule::check].
    fn validate_params(&self, _field: &Field<'_>) -> Result<(), Error> {
        Ok(())
    }

    /// Returns whether this rule must run when the field value is absent.
    fn validates_none(&self) -> bool {
        false
    }

    /// Returns whether the field satisfies this rule.
    fn check(&self, field: &Field<'_>) -> impl Future<Output = Result<bool, Error>> + Send;
}

// Only internal control rules can stop the current field. Public rules return bool.
pub(crate) enum Outcome {
    Pass,
    Fail,
    Stop,
}

impl From<bool> for Outcome {
    fn from(passed: bool) -> Self {
        if passed { Self::Pass } else { Self::Fail }
    }
}

pub(crate) type Run<'a> = Pin<Box<dyn Future<Output = Result<Outcome, Error>> + Send + 'a>>;

pub(crate) trait Metadata: Send + Sync {
    fn signature(&self) -> Signature;
    fn validate_params(&self, field: &Field<'_>) -> Result<(), Error>;
    fn validates_none(&self) -> bool;
}

pub(crate) trait Runner: Metadata {
    fn check<'a>(&'a self, field: &'a Field<'a>) -> Run<'a>;
}

impl<T: Rule> Metadata for T {
    fn signature(&self) -> Signature {
        Rule::signature(self)
    }
    fn validate_params(&self, field: &Field<'_>) -> Result<(), Error> {
        Rule::validate_params(self, field)
    }
    fn validates_none(&self) -> bool {
        Rule::validates_none(self)
    }
}

impl<T: Rule> Runner for T {
    fn check<'a>(&'a self, field: &'a Field<'a>) -> Run<'a> {
        Box::pin(async move { Rule::check(self, field).await.map(Outcome::from) })
    }
}
