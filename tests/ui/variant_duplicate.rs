use halo::validator::prelude::*;

#[derive(Validate)]
#[serde(rename_all = "snake_case")]
enum Login {
    UserPassword,
    #[serde(rename = "user_password")]
    Guest,
}

fn main() {}
