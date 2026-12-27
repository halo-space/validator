use super::{FieldRef, Kind, Segment, Value};

// Presence and length are properties of the wrapper. A nested element
// can implement Validate without exposing its contents through Value.
pub struct Shape {
    kind: Kind,
    len: Option<usize>,
}

impl Shape {
    pub fn nested(present: bool) -> Self {
        Self {
            kind: if present { Kind::Other } else { Kind::Option },
            len: None,
        }
    }

    pub fn collection(kind: Kind, len: usize) -> Self {
        Self {
            kind,
            len: Some(len),
        }
    }
}

impl Value for Shape {
    fn kind(&self) -> Kind {
        self.kind
    }

    fn is_none(&self) -> bool {
        self.kind == Kind::Option
    }

    fn required(&self) -> bool {
        !self.is_none() && self.len != Some(0)
    }

    fn len(&self) -> Option<usize> {
        self.len
    }
}

// Prefer an existing Value implementation. Autoref selects the fallback
// only when the nested type has no Value implementation.
pub trait Inspect<'a> {
    type Output: Value + 'a;

    fn view(self, shape: &'a Shape) -> &'a Self::Output;
    fn field_ref(self, name: &'a str) -> Option<FieldRef<'a>>;
}

impl<'a, T: Value> Inspect<'a> for Segment<'a, T> {
    type Output = T;

    fn view(self, _: &'a Shape) -> &'a T {
        self.0
    }

    fn field_ref(self, name: &'a str) -> Option<FieldRef<'a>> {
        Some(FieldRef::new(name, self.0))
    }
}

impl<'a, T> Inspect<'a> for &Segment<'a, T> {
    type Output = Shape;

    fn view(self, shape: &'a Shape) -> &'a Shape {
        shape
    }

    fn field_ref(self, _: &'a str) -> Option<FieldRef<'a>> {
        None
    }
}
