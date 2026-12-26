use halo::validator::{prelude::*, valid::Valid};

mod std {}
struct Vec;
struct Option;
struct Some;
struct None;
struct Ok;
struct Err;

#[allow(unused_macros)]
macro_rules! matches {
    ($($tt:tt)*) => { compile_error!("shadowed matches") }
}

#[derive(Debug, Validate)]
struct Item {
    #[validate(required)]
    name: String,
}

#[derive(Validate)]
#[validate(check = "check")]
struct Payload {
    name: String,
    #[validate(eq_field = "name")]
    copy: String,
    #[validate(nested)]
    item: ::core::option::Option<Item>,
    #[validate(unique = "name", dive(nested))]
    items: ::std::vec::Vec<Item>,
}

async fn check(_: &Payload, _: &mut Valid<'_>) {}

#[derive(Validate)]
struct Borrowed<'__validator> {
    #[validate(required)]
    name: &'__validator str,
}

fn main() {}
