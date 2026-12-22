//! All positions are relative to the desktop, including monitors to the left or above.
use crate::local::Geometry;
pub type Rect = (i32, i32, i32, i32);

pub fn contains(rect: Rect, g: &Geometry) -> bool {
    let (x, y, w, h) = rect;
    g.x >= x && g.y >= y && g.x < x.saturating_add(w) && g.y < y.saturating_add(h)
}

pub fn fit(mut g: Geometry, rect: Rect) -> Geometry {
    let (x, y, w, h) = rect;
    g.w = g.w.max(200).min(w.max(1));
    g.h = g.h.max(120).min(h.max(1));
    g.x = g.x.clamp(x, x.saturating_add(w.saturating_sub(g.w).max(0)));
    g.y = g.y.clamp(y, y.saturating_add(h.saturating_sub(g.h).max(0)));
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(x: i32, y: i32) -> Geometry {
        Geometry { workspace: "1".into(), monitor: "DP-1".into(), x, y, w: 320, h: 240 }
    }

    #[test]
    fn preserves_position_and_size_on_left_screen() {
        let bounds = (-1920, 0, 1920, 1040);
        let g = note(-1200, 240);
        assert!(contains(bounds, &g));
        assert!(!contains((0, 0, 1920, 1080), &g));
        assert_eq!(fit(g.clone(), bounds), g);
    }

    #[test]
    fn clamps_after_resolution_change_and_handles_missing_monitor() {
        let bounds = (0, 0, 1024, 720);
        assert_eq!(fit(note(990, 695), bounds), note(704, 480));
        assert_eq!(fit(note(-1920, -200), bounds), note(0, 0));
        let g = fit(Geometry { w: i32::MAX, h: 0, ..note(100, 100) }, bounds);
        assert_eq!((g.x, g.w, g.h), (0, 1024, 120));
    }
}
