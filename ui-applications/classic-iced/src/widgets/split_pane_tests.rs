use super::*;

#[test]
fn clamp_split_percent_enforces_20_to_60_bounds() {
    assert_eq!(clamp_split_percent(0), ICED_RESULTS_LIST_WIDTH_PERCENT_MIN);
    assert_eq!(clamp_split_percent(19), ICED_RESULTS_LIST_WIDTH_PERCENT_MIN);
    assert_eq!(clamp_split_percent(20), 20);
    assert_eq!(clamp_split_percent(30), 30);
    assert_eq!(clamp_split_percent(60), 60);
    assert_eq!(clamp_split_percent(61), ICED_RESULTS_LIST_WIDTH_PERCENT_MAX);
    assert_eq!(
        clamp_split_percent(100),
        ICED_RESULTS_LIST_WIDTH_PERCENT_MAX
    );
}

#[test]
fn compute_split_percent_maps_pointer_coordinates_and_clamps() {
    let total_width = 1000.0 + DIVIDER_HANDLE_WIDTH;
    assert_eq!(compute_split_percent(0.0, 0.0, total_width), 20);
    assert_eq!(compute_split_percent(-50.0, 0.0, total_width), 20);
    assert_eq!(
        compute_split_percent(300.0 + DIVIDER_HANDLE_WIDTH * 0.5, 0.0, total_width),
        30
    );
    assert_eq!(
        compute_split_percent(500.0 + DIVIDER_HANDLE_WIDTH * 0.5, 0.0, total_width),
        50
    );
    assert_eq!(compute_split_percent(950.0, 0.0, total_width), 60);
}

#[test]
fn split_pane_widths_sum_to_total_width() {
    let (left, divider, right) = split_pane_widths(1008.0, 30);
    assert_eq!(divider, DIVIDER_HANDLE_WIDTH);
    assert_eq!(left, 300.0);
    assert_eq!(right, 700.0);
    assert_eq!(left + divider + right, 1008.0);
}
