use halo::validator::prelude::*;

#[derive(Validate)]
#[serde(rename_all = "CamelCase")]
struct Invalid {
    user_name: String,
}

fn main() {}
