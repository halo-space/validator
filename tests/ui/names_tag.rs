use halo::validator::prelude::*;

#[derive(Validate)]
#[serde(tag = "kind")]
struct Event {
    #[serde(rename = "kind")]
    code: String,
}

fn main() {}
