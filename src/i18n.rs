mod catalog;
mod en;
mod locale;
mod template;
mod translator;
mod zh_cn;

pub use catalog::Catalog;
pub use locale::Locale;
pub use template::{RenderFn, Template};
pub use translator::{Context, Message, Translator};

/// Creates an empty locale catalog.
pub fn new() -> Catalog {
    Catalog::new()
}

/// Creates a translator with the built-in Simplified Chinese locale.
pub fn zh_cn() -> Translator<'static> {
    Translator::owned(zh_cn::locale())
}

/// Creates a translator with the built-in English locale.
pub fn en() -> Translator<'static> {
    Translator::owned(en::locale())
}

#[cfg(test)]
mod tests {
    use crate::core::Registry;

    use super::*;

    #[test]
    fn outer_custom_parameter_takes_priority_over_nested_placeholders() {
        use crate::{FieldError, Kind, Namespace, Params};

        let mut params = Params::new();
        params.insert("名{rule", "inner");
        params.insert("外{名{rule", "{field}");
        let error = FieldError::new(
            Namespace::new("Item.id"),
            "id".into(),
            Kind::String,
            "check".into(),
            None,
            params,
        );
        let locale = Locale::new("test").rule("check", "{外{名{rule} {{名{rule} {{rule}");
        let messages = new().use_locale(locale).locale("test").render(&[error]);
        assert_eq!(messages[0].text, "{field} {inner {check");
    }

    #[test]
    fn built_in_locales_cover_default_rules_aliases_and_internal_errors() {
        let registry = Registry::new().expect("default rules and aliases must load");

        let mut names = registry
            .rule_names()
            .chain(registry.alias_names())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        names.extend(crate::schema::internal_rule_names().map(str::to_owned));

        assert_locale_covers("zh-CN", &zh_cn::locale(), &names);
        assert_locale_covers("en", &en::locale(), &names);
    }

    fn assert_locale_covers(locale_name: &str, locale: &Locale, names: &[String]) {
        let missing = names
            .iter()
            .filter(|name| !locale.has_rule(name))
            .collect::<Vec<_>>();

        assert!(
            missing.is_empty(),
            "{locale_name} missing i18n templates: {missing:?}"
        );
    }
}
