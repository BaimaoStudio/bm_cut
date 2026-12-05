/// Pure hover timing policy. Geometry and window activation remain in the native adapter.
#[derive(Default)]
pub struct Dwell {
    hover: Option<u64>,
    leave: Option<u64>,
    dismissed: bool,
}
impl Dwell {
    pub fn dismiss(&mut self) {
        self.hover = None;
        self.leave = None;
        self.dismissed = true;
    }
    pub fn decide(
        &mut self,
        now: u64,
        open: bool,
        sensor: bool,
        panel: bool,
        protected: bool,
        fullscreen: bool,
    ) -> Option<bool> {
        if self.dismissed {
            // An explicit reveal can override dismissal without moving the mouse.
            if !open && (sensor || panel) {
                return None;
            }
            self.dismissed = false;
        }
        // A closing HWND still covers the pointer. Never let that geometry
        // reverse a fullscreen close, even if the foreground changes again.
        if fullscreen {
            self.hover = None;
            self.leave = None;
            if open && !protected {
                self.dismissed = sensor || panel;
                return Some(false);
            }
            return None;
        }
        if panel {
            self.leave = None;
            self.hover = None;
            return if !open { Some(true) } else { None };
        }
        if sensor {
            self.leave = None;
            let since = *self.hover.get_or_insert(now);
            if !open && now.saturating_sub(since) >= 130 {
                return Some(true);
            }
        } else {
            self.hover = None;
        }
        if open && !sensor && !protected {
            let since = *self.leave.get_or_insert(now);
            if now.saturating_sub(since) >= 500 {
                return Some(false);
            }
        } else {
            self.leave = None;
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hover_and_reentry_are_debounced() {
        let mut d = Dwell::default();
        assert_eq!(d.decide(0, false, true, false, false, false), None);
        assert_eq!(d.decide(129, false, true, false, false, false), None);
        assert_eq!(d.decide(130, false, true, false, false, false), Some(true));
        assert_eq!(d.decide(200, true, false, false, false, false), None);
        assert_eq!(d.decide(600, true, true, false, false, false), None);
        assert_eq!(d.decide(700, true, false, false, false, false), None);
        assert_eq!(d.decide(1199, true, false, false, false, false), None);
        assert_eq!(
            d.decide(1200, true, false, false, false, false),
            Some(false)
        );
    }
    #[test]
    fn operations_hold_and_fullscreen_suppresses() {
        let mut d = Dwell::default();
        assert_eq!(d.decide(0, true, false, false, true, false), None);
        assert_eq!(d.decide(1000, true, false, false, true, false), None);
        assert_eq!(d.decide(1001, true, false, false, false, true), Some(false));
        assert_eq!(d.decide(1100, false, false, true, false, false), Some(true));
    }
    #[test]
    fn fullscreen_close_cannot_reopen_from_the_animating_panel() {
        let mut d = Dwell::default();
        let mut open = true;
        let mut transitions = Vec::new();
        for now in (0..1000).step_by(16) {
            // The HWND stays in place throughout the 180 ms closing animation.
            let panel = open || now < 180;
            if let Some(next) = d.decide(now, open, false, panel, false, true) {
                transitions.push(next);
                open = next;
            }
        }
        assert_eq!(transitions, [false]);
    }

    #[test]
    fn stationary_top_edge_requires_a_fresh_hover_after_fullscreen_close() {
        let mut d = Dwell::default();
        assert_eq!(d.decide(0, false, true, false, false, false), None);
        assert_eq!(d.decide(130, false, true, false, false, false), Some(true));
        for now in (146..1200).step_by(16) {
            assert_eq!(d.decide(now, true, true, true, false, false), None);
        }
        assert_eq!(d.decide(1200, true, true, true, false, true), Some(false));
        for now in (1216..3000).step_by(16) {
            // Foreground changes must not restart hover under a stationary pointer.
            let fullscreen = (now / 500) % 2 == 0;
            assert_eq!(
                d.decide(now, false, true, now < 1380, false, fullscreen),
                None
            );
        }
        assert_eq!(d.decide(3000, false, false, false, false, false), None);
        assert_eq!(d.decide(3016, false, true, false, false, false), None);
        assert_eq!(d.decide(3146, false, true, false, false, false), Some(true));
    }

    #[test]
    fn fullscreen_resets_pending_hover_but_keeps_protected_drawer_open() {
        let mut d = Dwell::default();
        assert_eq!(d.decide(0, false, true, false, false, false), None);
        assert_eq!(d.decide(100, false, true, false, false, true), None);
        assert_eq!(d.decide(200, false, true, false, false, false), None);
        assert_eq!(d.decide(330, false, true, false, false, false), Some(true));
        assert_eq!(d.decide(350, true, false, true, true, true), None);
        assert_eq!(d.decide(900, true, false, false, true, true), None);
        assert_eq!(d.decide(920, true, false, false, false, true), Some(false));
    }

    #[test]
    fn explicit_close_waits_for_pointer_to_leave_before_reopening() {
        let mut d = Dwell::default();
        d.dismiss();
        assert_eq!(d.decide(0, false, false, true, false, false), None);
        assert_eq!(d.decide(200, false, true, false, false, false), None);
        assert_eq!(d.decide(300, false, false, false, false, false), None);
        assert_eq!(d.decide(400, false, true, false, false, false), None);
        assert_eq!(d.decide(530, false, true, false, false, false), Some(true));
    }
}
