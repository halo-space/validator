use halo::validator::prelude::*;

#[derive(Validate)]
#[serde(rename_all = "camelCase")]
struct Profile {
    user_name: String,
}

#[derive(Validate)]
struct User {
    #[serde(rename = "userName")]
    name: String,
    #[serde(flatten)]
    #[validate(nested)]
    profile: Option<Profile>,
}

fn main() {}
