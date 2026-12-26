use halo::validator::prelude::*;

#[derive(Validate)]
struct DuplicateName {
    left: String,
    #[validate(field(name = "ne_field", name = "eq_field", target = "left"))]
    right: String,
}

#[derive(Validate)]
struct DuplicateParam {
    left: String,
    #[validate(field(name = "eq_field", param = "other", param = "compare", target = "left"))]
    right: String,
}

#[derive(Validate)]
struct DuplicateTarget {
    password: String,
    hint: String,
    #[validate(field(name = "eq_field", target = "password", target = "hint"))]
    confirm: String,
}

fn main() {}
