//! Checks the messages and source locations of composition diagnostics.

#[test]
fn composition_diagnostics() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/*.rs");
    cases.pass("tests/ui/pass/*.rs");
}
