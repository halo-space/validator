use super::Output;
use serde::ser::{self, Serialize};
use serde_json::{Error, Result, Value};

pub(super) struct Sequence<'a> {
    output: Output<'a>,
    variant: Option<&'static str>,
    values: Vec<Value>,
}

impl<'a> Sequence<'a> {
    pub(super) fn new(
        output: Output<'a>,
        len: Option<usize>,
        variant: Option<&'static str>,
    ) -> Self {
        // Length hints are untrusted, and ignored arrays need no buffer.
        let capacity = if output.plan.keep() {
            len.unwrap_or(0).min(4096)
        } else {
            0
        };
        Self {
            output,
            variant,
            values: Vec::with_capacity(capacity),
        }
    }
    fn push<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        let item = Output {
            plan: self.output.plan.item(),
            ..self.output
        };
        let value = item.write(value)?;
        if item.plan.keep() {
            self.values.push(value);
        }
        Ok(())
    }
    fn finish(self) -> Value {
        let array = Value::Array(self.values);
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
