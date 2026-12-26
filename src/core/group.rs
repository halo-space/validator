mod compile;
mod execute;
mod model;
mod validate;

pub(crate) use self::model::{FieldMeta, Flow, Group};

#[cfg(test)]
mod tests {
    use super::model::Mode;

    #[test]
    fn modes_expose_only_their_declared_context() {
        assert!(!Mode::Value.fields());
        assert!(!Mode::Value.items());

        for mode in [Mode::Fields, Mode::Schema] {
            assert!(mode.fields());
            assert!(!mode.items());
        }

        for mode in [Mode::FieldsAndItems, Mode::SchemaWithItems] {
            assert!(mode.fields());
            assert!(mode.items());
        }
    }

    #[test]
    fn only_schema_modes_preserve_context_inside_aliases() {
        assert_eq!(Mode::Value.alias(), Mode::Value);
        assert_eq!(Mode::Fields.alias(), Mode::Value);
        assert_eq!(Mode::FieldsAndItems.alias(), Mode::Value);
        assert_eq!(Mode::Schema.alias(), Mode::Schema);
        assert_eq!(Mode::SchemaWithItems.alias(), Mode::SchemaWithItems);
    }
}
