//! Grid placement for Roblox windows across one or more monitors.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Lay out `count` windows of `w`×`h` in a grid, filling each work area in
/// turn. Once every monitor is full, further windows cascade over the grid
/// with a small offset so none end up off-screen.
pub fn grid_slots(areas: &[Rect], w: i32, h: i32, count: usize) -> Vec<Rect> {
    if areas.is_empty() || count == 0 || w <= 0 || h <= 0 {
        return Vec::new();
    }
    let mut cells = Vec::new();
    for a in areas {
        let ww = w.min(a.w);
        let hh = h.min(a.h);
        let cols = (a.w / ww).max(1);
        let rows = (a.h / hh).max(1);
        for r in 0..rows {
            for c in 0..cols {
                cells.push(Rect { x: a.x + c * ww, y: a.y + r * hh, w: ww, h: hh });
            }
        }
    }
    let capacity = cells.len();
    (0..count)
        .map(|i| {
            let base = cells[i % capacity];
            let layer = (i / capacity) as i32;
            Rect { x: base.x + layer * 32, y: base.y + layer * 32, ..base }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_one_monitor_then_the_next() {
        let areas = [Rect { x: 0, y: 0, w: 1920, h: 1040 }, Rect { x: 1920, y: 0, w: 1920, h: 1040 }];
        let slots = grid_slots(&areas, 640, 520, 8);
        // 3 cols x 2 rows per monitor.
        assert_eq!(slots[0], Rect { x: 0, y: 0, w: 640, h: 520 });
        assert_eq!(slots[2], Rect { x: 1280, y: 0, w: 640, h: 520 });
        assert_eq!(slots[3], Rect { x: 0, y: 520, w: 640, h: 520 });
        assert_eq!(slots[6], Rect { x: 1920, y: 0, w: 640, h: 520 });
    }

    #[test]
    fn overflow_cascades() {
        let areas = [Rect { x: 0, y: 0, w: 800, h: 600 }];
        let slots = grid_slots(&areas, 800, 600, 3);
        assert_eq!(slots[1], Rect { x: 32, y: 32, w: 800, h: 600 });
        assert_eq!(slots[2], Rect { x: 64, y: 64, w: 800, h: 600 });
    }

    #[test]
    fn window_larger_than_screen_is_clamped() {
        let areas = [Rect { x: 0, y: 0, w: 1280, h: 720 }];
        let slots = grid_slots(&areas, 1920, 1080, 1);
        assert_eq!(slots[0], Rect { x: 0, y: 0, w: 1280, h: 720 });
    }

    #[test]
    fn degenerate_inputs() {
        assert!(grid_slots(&[], 800, 600, 3).is_empty());
        assert!(grid_slots(&[Rect { x: 0, y: 0, w: 10, h: 10 }], 0, 600, 3).is_empty());
    }
}
