use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Item {
    #[validate(required)]
    name: String,
}

#[derive(Debug, Validate)]
struct Basket {
    enabled: bool,
    #[validate(required_if(enabled = true), nested)]
    detail: Option<Item>,
    #[validate(skip_unless(enabled = true), nested)]
    optional: Option<Item>,
    #[validate(min = 1, dive(nested))]
    items: Vec<Item>,
}

#[tokio::main]
async fn main() {
    let basket = Basket {
        enabled: false,
        detail: None,
        optional: None,
        items: vec![Item {
            name: "validator".to_owned(),
        }],
    };

    Validator::new().validate(&basket).await.unwrap();
}
