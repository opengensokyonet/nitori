//! Checks the messages and source locations of composition diagnostics.

#[test]
fn composition_diagnostics() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
