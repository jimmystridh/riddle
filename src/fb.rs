//! Geometry helpers. Drawing lives in surface.rs.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub w: usize,
    pub h: usize,
}

impl Screen {
    pub const fn new(w: usize, h: usize) -> Self {
        Self { w, h }
    }
}

pub const REMARKABLE_2: Screen = Screen::new(1404, 1872);
pub const PAPER_PRO: Screen = Screen::new(1620, 2160);

/// Grow-only pixel bounding box, used to build update/dissolve regions.
#[derive(Clone, Copy, Debug)]
pub struct BBox {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    screen: Screen,
}

impl BBox {
    pub fn empty(screen: Screen) -> Self {
        Self {
            x0: i32::MAX,
            y0: i32::MAX,
            x1: i32::MIN,
            y1: i32::MIN,
            screen,
        }
    }
    pub fn clear(&mut self) {
        self.x0 = i32::MAX;
        self.y0 = i32::MAX;
        self.x1 = i32::MIN;
        self.y1 = i32::MIN;
    }
    pub fn screen(&self) -> Screen {
        self.screen
    }
    pub fn is_empty(&self) -> bool {
        self.x0 > self.x1
    }
    pub fn add(&mut self, x: i32, y: i32, margin: i32) {
        self.x0 = self.x0.min(x - margin).max(0);
        self.y0 = self.y0.min(y - margin).max(0);
        self.x1 = self.x1.max(x + margin).min(self.screen.w as i32 - 1);
        self.y1 = self.y1.max(y + margin).min(self.screen.h as i32 - 1);
    }
    pub fn rect(&self) -> (i32, i32, i32, i32) {
        (
            self.x0,
            self.y0,
            self.x1 - self.x0 + 1,
            self.y1 - self.y0 + 1,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_follow_the_selected_panel() {
        for screen in [REMARKABLE_2, PAPER_PRO] {
            let mut bounds = BBox::empty(screen);
            bounds.add(-10, -20, 5);
            bounds.add(screen.w as i32 + 10, screen.h as i32 + 20, 5);
            assert_eq!(bounds.rect(), (0, 0, screen.w as i32, screen.h as i32));
        }
    }

    #[test]
    fn clear_preserves_the_panel_profile() {
        let mut bounds = BBox::empty(REMARKABLE_2);
        bounds.add(100, 200, 3);
        bounds.clear();
        bounds.add(1403, 1871, 10);
        assert_eq!(bounds.rect(), (1393, 1861, 11, 11));
    }
}
