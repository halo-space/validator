use halo::validator::prelude::*;

#[derive(Validate)]
#[serde(tag = "type")]
enum Event {
    User {
        #[serde(rename = "type")]
        kind: String,
    },
}

fn main() {}
