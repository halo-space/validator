use super::{Output, Plan};
use serde::ser::{self, Serialize};
use serde_json::{Error, Result, Value};

// The two input routes (Serde events and embedded JSON) must agree on
// both projection and length. Count only successfully checked elements.
pub(in crate::schema) enum Buffer {
    Values(Vec<Value>),
    Count(usize),
    Discard,
}

impl Buffer {
    pub(in crate::schema) fn new(plan: Plan<'_>, hint: Option<usize>) -> Self {
        match plan {
            Plan::Count => Self::Count(0),
            Plan::Discard => Self::Discard,
            _ => Self::Values(Vec::with_capacity(hint.unwrap_or(0).min(4096))),
        }
    }

    #[inline]
    pub(in crate::schema) fn push(&mut self, value: Value) {
        match self {
            Self::Values(values) => values.push(value),
            Self::Count(n) => *n += 1,
            Self::Discard => {}
        }
    }

    pub(in crate::schema) fn finish(self) -> Value {
        match self {
            Self::Values(values) => Value::Array(values),
            Self::Discard => Value::Null,
            // Preserve array type and emptiness. Only a Count node in a
            // projected subtree may decode the single length slot.
            Self::Count(0) => Value::Array(Vec::new()),
            Self::Count(n) => Value::Array(vec![n.into()]),
        }
    }
}

pub(in crate::schema) fn count(value: &Value) -> Option<usize> {
    match value.as_array()?.as_slice() {
        [] => Some(0),
        [n] => usize::try_from(n.as_u64()?).ok(),
        _ => unreachable!("counted array has at most one length slot"),
    }
}

pub(super) struct Sequence<'a> {
    output: Output<'a>,
    variant: Option<&'static str>,
    values: Buffer,
}

impl<'a> Sequence<'a> {
    pub(super) fn new(
        output: Output<'a>,
        len: Option<usize>,
        variant: Option<&'static str>,
    ) -> Self {
        Self {
            output,
            variant,
            values: Buffer::new(output.plan, len),
        }
    }
    fn push<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        let item = Output {
            plan: self.output.plan.item(),
            ..self.output
        };
        self.values.push(item.write(value)?);
        Ok(())
    }
    fn finish(self) -> Value {
        let array = self.values.finish();
        match self.variant {
            Some(name) => self.output.variant(name, array),
            None => array,
        }
    }
}

macro_rules! sequence {
    ($trait:ident, $method:ident) => {
        impl ser::$trait for Sequence<'_> {
            type Ok = Value;
            type Error = Error;
            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
                self.push(value)
            }
            fn end(self) -> Result<Value> {
                Ok(self.finish())
            }
        }
    };
}
sequence!(SerializeSeq, serialize_element);
sequence!(SerializeTuple, serialize_element);
sequence!(SerializeTupleStruct, serialize_field);
sequence!(SerializeTupleVariant, serialize_field);
