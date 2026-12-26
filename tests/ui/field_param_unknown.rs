use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Request {
    #[validate(field(name = "same", param = "other", target = "missing"))]
    right: String,
}

fn main() {}
