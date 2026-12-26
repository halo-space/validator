use std::collections::HashSet;

use serde::ser::{self, Error as _, Serialize};

use super::{Checked, key::Key};

pub(super) struct Object<C, K> {
    pub inner: C,
    pub depth: usize,
    pub keys: K,
}

const DUPLICATE: &str = "duplicate serialized object key";

impl<C: ser::SerializeMap> ser::SerializeMap for Object<C, HashSet<String>> {
    type Ok = C::Ok;
    type Error = C::Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Self::Error> {
        let name = Checked(key, self.depth)
            .serialize(Key)
            .map_err(C::Error::custom)?;
        self.inner.serialize_key(&name)?;
        if !self.keys.insert(name) {
            return Err(C::Error::custom(DUPLICATE));
        }
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.inner.serialize_value(&Checked(value, self.depth))
    }

    fn end(self) -> Result<Self::Ok, Self::Error> {
        self.inner.end()
    }
}

// Keep small structs allocation-free. Count emitted fields, since skipped fields
// and custom serializers can make the length hint differ from the actual size.
#[derive(Default)]
pub(super) struct Fields {
    inline: [Option<&'static str>; 8],
    extra: HashSet<&'static str>,
}

impl Fields {
    fn insert(&mut self, name: &'static str) -> bool {
        for slot in &mut self.inline {
            match slot {
                Some(key) if *key == name => return false,
                Some(_) => continue,
                None => {
                    *slot = Some(name);
                    return true;
                }
            }
        }
        self.extra.insert(name)
    }
}

macro_rules! fields {
    ($trait:ident) => {
        impl<C: ser::$trait> ser::$trait for Object<C, Fields> {
            type Ok = C::Ok;
            type Error = C::Error;

            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                key: &'static str,
                value: &T,
            ) -> Result<(), Self::Error> {
                if !self.keys.insert(key) {
                    return Err(C::Error::custom(DUPLICATE));
                }
                self.inner.serialize_field(key, &Checked(value, self.depth))
            }

            fn end(self) -> Result<Self::Ok, Self::Error> {
                self.inner.end()
            }
        }
    };
}

fields!(SerializeStruct);
fields!(SerializeStructVariant);
