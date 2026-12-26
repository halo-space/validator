use halo::validator::{prelude::*, valid::Valid};
use std::sync::atomic::{AtomicUsize, Ordering};

static CALLS: AtomicUsize = AtomicUsize::new(0);

#[derive(Validate)]
#[validate(check = "valid", check = "context", check = "validator")]
#[validate(check = "errors", check = "field_kind", check = "error_start")]
#[validate(check = "callbacks::valid", check = "Self::validate_payload")]
struct Payload {
    #[validate(required)]
    enabled: bool,
}

async fn valid(_: &Payload, _: &mut Valid<'_>) {
    CALLS.fetch_add(1, Ordering::Relaxed);
}

use valid as context;
use valid as validator;
use valid as errors;
use valid as field_kind;
use valid as error_start;

mod callbacks {
    pub(super) use super::valid;
}

impl Payload {
    async fn validate_payload(&self, out: &mut Valid<'_>) {
        valid(self, out).await;
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    Validator::new()
        .validate(&Payload { enabled: false })
        .await
        .unwrap();
    assert_eq!(CALLS.load(Ordering::Relaxed), 8);
}
