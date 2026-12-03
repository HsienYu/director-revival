//! Page zoom for the player window. Scaling the whole page (like Cmd+ in a
//! browser) keeps dirplayer's pointer-to-stage mapping consistent, unlike a
//! CSS transform on the stage.

/// How the movie's stage is scaled in the player window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Largest size that shows the whole stage.
    Fit,
    /// Smallest size that covers the window (edges may be cropped).
    Fill,
    /// The movie's own size.
    Actual,
}

impl Mode {
    /// The page's names: "fit", "fill", "none".
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "fit" => Some(Mode::Fit),
            "fill" => Some(Mode::Fill),
            "none" => Some(Mode::Actual),
            _ => None,
        }
    }
}

const MIN_ZOOM: f64 = 0.25;
const MAX_ZOOM: f64 = 8.0;

/// Zoom factor for a window of `window` logical pixels showing a stage of
/// `stage` pixels; 1.0 when either size is unknown or not finite.
pub fn zoom_for(mode: Mode, window: (f64, f64), stage: (u32, u32)) -> f64 {
    let (ww, wh) = window;
    let (sw, sh) = (f64::from(stage.0), f64::from(stage.1));
    if mode == Mode::Actual
        || !(ww.is_finite() && wh.is_finite())
        || ww <= 0.0
        || wh <= 0.0
        || sw <= 0.0
        || sh <= 0.0
    {
        return 1.0;
    }
    let (rx, ry) = (ww / sw, wh / sh);
    let z = if mode == Mode::Fit {
        rx.min(ry)
    } else {
        rx.max(ry)
    };
    z.clamp(MIN_ZOOM, MAX_ZOOM)
}
