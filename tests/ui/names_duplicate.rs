use halo::validator::prelude::*;

#[derive(Validate)]
#[serde(rename_all = "camelCase")]
struct Duplicate {
    user_name: String,
    #[serde(rename(serialize = "userName", deserialize = "other"))]
    other: String,
}

fn main() {}
