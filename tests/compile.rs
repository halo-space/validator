#[tokio::test]
async fn public_collection_contracts_compile() {
    let tests = trybuild::TestCases::new();
    tests.compile_fail("tests/ui/check_return.rs");
    tests.pass("tests/ui/collection_rules.rs");
    tests.pass("tests/ui/dive_nested.rs");
    tests.pass("tests/ui/hygiene.rs");
    tests.pass("tests/ui/callback_names.rs");
    tests.compile_fail("tests/ui/field_path_conditional.rs");
    tests.compile_fail("tests/ui/field_path_invalid_syntax.rs");
    tests.compile_fail("tests/ui/field_path_private.rs");
    tests.compile_fail("tests/ui/field_path_unknown_first.rs");
    tests.compile_fail("tests/ui/field_param_unknown.rs");
    tests.compile_fail("tests/ui/field_duplicate.rs");
    tests.compile_fail("tests/ui/names_duplicate.rs");
    tests.compile_fail("tests/ui/names_flatten.rs");
    tests.compile_fail("tests/ui/names_invalid.rs");
    tests.compile_fail("tests/ui/field_path_unknown_nested.rs");
    tests.compile_fail("tests/ui/unique_field_invalid_container.rs");
    tests.compile_fail("tests/ui/unique_field_missing.rs");
    tests.pass("tests/ui/unique_field_path.rs");
    tests.compile_fail("tests/ui/unique_fields_duplicate.rs");
    tests.compile_fail("tests/ui/unique_fields_empty.rs");
    tests.compile_fail("tests/ui/unique_fields_invalid_path.rs");
    tests.compile_fail("tests/ui/unique_fields_private.rs");
    tests.compile_fail("tests/ui/unique_field_syntax.rs");
}
