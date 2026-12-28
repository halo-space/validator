//! Typed validation for Rust structs, enums, individual values, and dynamic schemas.
//!
//! Start with [`Validate`] and [`Validator`] for derive-based validation. Use
//! [`Schema`] for YAML/JSON-driven validation, [`Rule`] for custom rules, and
//! [`Value`] for custom value types.
#![warn(missing_docs)]
#![allow(async_fn_in_trait)]

extern crate self as halo;

mod core;
mod i18n;
mod rule;
mod rules;
mod schema;
mod target;
mod traits;
mod valid;
/// Public validation API. Import [validator::prelude] for common types.
pub mod validator;

pub(crate) use self::target::field_error;
pub(crate) use self::validator::prelude::*;
