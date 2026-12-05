//! AppKit uses global points, with the Y axis pointing up. This module also
//! runs on the development host so screen changes can be tested without a Mac.
use crate::dwell::Dwell;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    pub fn contains(self, x: f64, y: f64) -> bool {
        // A shared horizontal boundary belongs to the top edge of the lower screen.
        x >= self.x && x < self.x + self.width && y > self.y && y <= self.y + self.height
    }

    pub fn sensor(self, x: f64, y: f64, down: bool) -> bool {
        self.contains(x, y)
            && (x - self.x - self.width / 2.).abs() <= 150.
            && y >= self.y + self.height - if down { 3. } else { 10. }
    }

    pub fn panel(self, managing: bool) -> Self {
        let width = (self.width - 40.).clamp(1., 1200.);
        let height = (self.height - 24.).clamp(1., if managing { 560. } else { 420. });
        Self {
            x: (self.x + (self.width - width) / 2.).round(),
            y: self.y + self.height - height,
            width,
            height,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Reveal,
    Close,
    Stay,
}

pub fn shortcut(open_on: Option<Frame>, pointer: Frame) -> Action {
    if open_on == Some(pointer) {
        Action::Close
    } else {
        Action::Reveal
    }
}

#[derive(Default)]
pub struct Hover {
    edge: Option<Frame>,
    timer: Dwell,
}

impl Hover {
    pub fn dismiss(&mut self, edge: Option<Frame>) {
        self.edge = edge;
        self.timer.dismiss();
    }

    pub fn decide(
        &mut self,
        now: u64,
        open_on: Option<Frame>,
        edge: Option<Frame>,
        over_panel: bool,
        protected: bool,
    ) -> Action {
        // Only one edge can be under the pointer. Never carry pending time
        // or an explicit dismissal between displays, even on adjacent ticks.
        if self.edge != edge {
            self.edge = edge;
            self.timer = Dwell::default();
        }
        let open_here = open_on.is_some() && (edge.is_none() || open_on == edge);
        match self
            .timer
            .decide(now, open_here, edge.is_some(), over_panel, protected, false)
        {
            Some(true) => Action::Reveal,
            Some(false) => Action::Close,
            None => Action::Stay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{shortcut, Action::*, Frame, Hover};
    const A: Frame = Frame {
        x: 0.,
        y: 0.,
        width: 1440.,
        height: 900.,
    };
    const B: Frame = Frame {
        x: -1920.,
        y: -180.,
        width: 1920.,
        height: 1080.,
    };

    #[test]
    fn shortcut_transfers_an_open_panel_and_only_toggles_on_the_same_screen() {
        assert_eq!(shortcut(None, B), Reveal);
        assert_eq!(shortcut(Some(A), B), Reveal);
        assert_eq!(shortcut(Some(B), B), Close);
        assert_eq!(shortcut(Some(B), A), Reveal);
    }

    #[test]
    fn each_edge_requires_its_own_dwell_even_when_the_old_panel_is_pinned() {
        let mut h = Hover::default();
        assert_eq!(h.decide(0, None, Some(A), false, false), Stay);
        assert_eq!(h.decide(120, None, Some(B), false, false), Stay);
        assert_eq!(h.decide(249, None, Some(B), false, false), Stay);
        assert_eq!(h.decide(250, None, Some(B), false, false), Reveal);
        assert_eq!(h.decide(270, Some(B), None, false, true), Stay);
        assert_eq!(h.decide(980, Some(B), None, false, true), Stay);
        assert_eq!(h.decide(1000, Some(B), Some(A), false, true), Stay);
        assert_eq!(h.decide(1130, Some(B), Some(A), false, true), Reveal);
        assert_eq!(h.decide(1300, Some(A), Some(A), false, true), Stay);
    }

    #[test]
    fn closing_one_edge_does_not_disable_another_or_reopen_under_a_stationary_cursor() {
        let mut h = Hover::default();
        h.dismiss(Some(A));
        assert_eq!(h.decide(500, None, Some(A), false, false), Stay);
        assert_eq!(h.decide(600, None, Some(B), false, false), Stay);
        assert_eq!(h.decide(730, None, Some(B), false, false), Reveal);
        assert_eq!(h.decide(750, Some(B), None, false, false), Stay);
        assert_eq!(h.decide(1249, Some(B), None, false, false), Stay);
        assert_eq!(h.decide(1250, Some(B), None, false, false), Close);
    }

    #[test]
    fn negative_origins_stacked_screens_and_menu_bar_insets_use_logical_points() {
        assert!(B.sensor(-960., 892., false));
        assert!(!B.sensor(-960., 892., true));
        assert!(!B.sensor(-1., 899., false));
        let upper = Frame { y: 900., ..A };
        assert!(!upper.contains(720., 900.));
        assert!(A.sensor(720., 900., true));
        let work = Frame {
            x: -1920.,
            y: -130.,
            width: 1920.,
            height: 1000.,
        };
        assert_eq!(
            work.panel(false),
            Frame {
                x: -1560.,
                y: 450.,
                width: 1200.,
                height: 420.
            }
        );
        let small = Frame {
            x: 400.,
            y: 900.,
            width: 900.,
            height: 500.,
        };
        assert_eq!(
            small.panel(true),
            Frame {
                x: 420.,
                y: 924.,
                width: 860.,
                height: 476.
            }
        );
    }
}
