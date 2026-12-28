use halo::validator::prelude::*;

#[derive(Validate, serde::Serialize)]
#[serde(rename_all = "snake_case", rename_all_fields = "camelCase")]
enum Login {
    Password {
        #[validate(required)]
        user_name: String,
        #[validate(length(min = 8))]
        password: String,
    },
    Sms {
        #[validate(required)]
        phone: String,
        #[validate(length(exact = 6))]
        code: String,
    },
    Token(#[validate(required)] String),
    Pair(#[validate(required)] String, #[validate(min = 1)] u32),
    Guest,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let validator = Validator::new();
    let login = Login::Password {
        user_name: String::new(),
        password: "short".into(),
    };
    let error = validator
        .partial(&login, ["Password.user_name"])
        .await
        .unwrap_err();
    let fields = error.fields().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "password.userName");
    assert_eq!(
        fields[0].struct_namespace().as_str(),
        "Login.Password.user_name"
    );

    validator
        .validate(&Login::Sms {
            phone: "12345678".into(),
            code: "123456".into(),
        })
        .await?;
    validator.validate(&Login::Token("token".into())).await?;
    validator
        .partial(&Login::Pair(String::new(), 1), ["Pair[1]"])
        .await?;
    validator.validate(&Login::Guest).await
}
