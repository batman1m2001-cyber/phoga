//! The demanding-user cases and the fuzz invariants from `examples/torture.rs`, run as a
//! test so they cannot quietly regress.
#[path = "../examples/torture.rs"]
#[allow(dead_code)]
mod torture;

#[test]
fn every_nasty_case_types_right_and_fuzz_breaks_nothing() {
    assert_eq!(torture::run_all(20_000), 0, "see the FAIL lines above");
}
