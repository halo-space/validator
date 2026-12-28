use halo::validator::prelude::*;

#[derive(Validate)]
#[serde(tag = "kind", content = "kind")]
enum Ambiguous {
    Entry(String),
}

#[derive(Validate)]
#[serde(tag = "kind")]
enum Internal {
    Pair(String, String),
}

fn main() {}
