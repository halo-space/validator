use halo::validator::prelude::*;

#[derive(Validate)]
enum Password {
    First { password: String },
    Second {
        #[validate(eq_field = "password")]
        confirm: String,
    },
}

fn main() {}
