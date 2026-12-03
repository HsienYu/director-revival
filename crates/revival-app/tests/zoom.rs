//! Page zoom for the player window: Fit, Fill and 1:1.

use revival_app::zoom::{Mode, zoom_for};

#[test]
fn fit_scales_the_stage_to_the_smaller_ratio() {
    // 800x600 stage in a 1600x900 window: height limits, 1.5x
    assert!((zoom_for(Mode::Fit, (1600.0, 900.0), (800, 600)) - 1.5).abs() < 1e-9);
    // shrinks too: 400x300 window
    assert!((zoom_for(Mode::Fit, (400.0, 300.0), (800, 600)) - 0.5).abs() < 1e-9);
}

#[test]
fn fill_scales_to_the_larger_ratio_so_nothing_is_letterboxed() {
    assert!((zoom_for(Mode::Fill, (1600.0, 900.0), (800, 600)) - 2.0).abs() < 1e-9);
}

#[test]
fn one_to_one_is_always_1() {
    assert_eq!(zoom_for(Mode::Actual, (1600.0, 900.0), (800, 600)), 1.0);
}

#[test]
fn absurd_inputs_give_a_bounded_zoom() {
    assert_eq!(
        zoom_for(Mode::Fit, (0.0, 0.0), (800, 600)),
        1.0,
        "no window size yet"
    );
    assert_eq!(
        zoom_for(Mode::Fit, (1600.0, 900.0), (0, 0)),
        1.0,
        "no stage size"
    );
    assert!(zoom_for(Mode::Fill, (100_000.0, 100_000.0), (1, 1)) <= 8.0);
    assert!(zoom_for(Mode::Fit, (10.0, 10.0), (8000, 8000)) >= 0.25);
    assert_eq!(zoom_for(Mode::Fit, (f64::NAN, 900.0), (800, 600)), 1.0);
}

#[test]
fn modes_parse_from_the_page_and_reject_anything_else() {
    assert_eq!(Mode::parse("fit"), Some(Mode::Fit));
    assert_eq!(Mode::parse("fill"), Some(Mode::Fill));
    assert_eq!(Mode::parse("none"), Some(Mode::Actual));
    assert_eq!(Mode::parse("FIT; rm -rf"), None);
}
