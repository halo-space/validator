use halo::validator::prelude::*;
use std::sync::Arc;

struct Tenant {
    id: i64,
}

struct Owns;
impl Rule for Owns {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        Ok(field
            .context::<Tenant>()
            .is_some_and(|tenant| field.value().int() == Some(i128::from(tenant.id))))
    }
}

#[derive(Validate)]
struct Invoice {
    #[validate(owns)]
    tenant_id: i64,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let validator = Validator::new().rule("owns", Owns)?;
    let plan = validator.compile::<i64>("owns")?;

    let tenant = Arc::new(Tenant { id: 7 });
    let request = validator.with_context(Arc::clone(&tenant));
    request.validate(&Invoice { tenant_id: 7 }).await?;
    assert!(request.value(&8_i64, "owns").await.unwrap_err().is_failed());
    plan.with_context(tenant).check(&7).await?;
    assert!(validator.context::<Tenant>().is_none());
    Ok(())
}
