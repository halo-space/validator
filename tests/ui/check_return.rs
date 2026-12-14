use halo::validator::{prelude::*, valid::Valid};

#[derive(Validate)]
#[validate(check = "reject")]
struct Data {
    enabled: bool,
}

async fn reject(data: &Data, _: &mut Valid<'_>) -> bool {
    data.enabled
}

#[derive(Validate)]
#[validate(check = "fallible")]
struct Input {
    enabled: bool,
}

async fn fallible(_: &Input, _: &mut Valid<'_>) -> Result<(), Error> {
    Err(Error::MissingSchema)
}

fn main() {}
