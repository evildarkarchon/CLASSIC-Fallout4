use super::*;

#[test]
fn test_get_runtime_returns_same_instance() {
    let rt1 = get_runtime();
    let rt2 = get_runtime();
    // Both should be the same pointer (from LazyLock)
    assert!(std::ptr::eq(rt1, rt2));
}

#[test]
fn test_runtime_can_block_on() {
    let result = get_runtime().block_on(async { 42 });
    assert_eq!(result, 42);
}
