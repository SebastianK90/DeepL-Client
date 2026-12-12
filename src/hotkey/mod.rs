use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

/// Linux: one trigger per pair of distinct C presses; auto-repeat never counts.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub struct DoubleCopy {
    first: Option<Instant>,
    c_down: bool,
    window: Duration,
}
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl DoubleCopy {
    pub fn new(ms: u64) -> Self {
        Self {
            first: None,
            c_down: false,
            window: Duration::from_millis(ms),
        }
    }
    pub fn event(&mut self, is_c: bool, down: bool, ctrl: bool, now: Instant) -> bool {
        if !is_c {
            if down {
                self.first = None;
            }
            return false;
        }
        if !down {
            self.c_down = false;
            return false;
        }
        if self.c_down {
            return false;
        }
        self.c_down = true;
        if !ctrl {
            self.first = None;
            return false;
        }
        if self
            .first
            .take()
            .is_some_and(|t| now.duration_since(t) <= self.window)
        {
            return true;
        }
        self.first = Some(now);
        false
    }
    pub fn reset(&mut self) {
        self.first = None;
    }
}

/// Windows: Ctrl+C+C seen as two clipboard updates while Ctrl is held. This needs no
/// system-wide keyboard hook. Updates closer than `SAME_COPY` belong to one copy,
/// because some programs write the clipboard several times for a single Ctrl+C.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub struct DoubleClipboard {
    last: Option<Instant>,
    window: Duration,
}
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
impl DoubleClipboard {
    const SAME_COPY: Duration = Duration::from_millis(70);
    pub fn new(ms: u64) -> Self {
        Self {
            last: None,
            window: Duration::from_millis(ms),
        }
    }
    /// `ctrl_copy`: Ctrl alone was held and another program wrote the clipboard.
    pub fn update(&mut self, ctrl_copy: bool, now: Instant) -> bool {
        if !ctrl_copy {
            self.last = None;
            return false;
        }
        match self.last.map(|first| now.duration_since(first)) {
            // Same copy, or key auto-repeat: slide, so a held Ctrl+C never triggers.
            Some(gap) if gap < Self::SAME_COPY => {
                self.last = Some(now);
                false
            }
            Some(gap) if gap <= self.window => {
                self.last = None;
                true
            }
            _ => {
                self.last = Some(now);
                false
            }
        }
    }
}

pub fn start(app: tauri::AppHandle, ms: u64) {
    #[cfg(target_os = "windows")]
    windows::start(app, ms);
    #[cfg(target_os = "linux")]
    linux::start(app, ms);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_ctrl_copies_trigger_once_and_one_copy_with_several_updates_does_not() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut d = DoubleClipboard::new(350);
        // One Ctrl+C that writes the clipboard three times.
        assert!(!d.update(true, t));
        assert!(!d.update(true, ms(5)));
        assert!(!d.update(true, ms(40)));
        // The second press, then a third one starts a new pair.
        assert!(d.update(true, ms(200)));
        assert!(!d.update(true, ms(300)));
        // Too slow: the later copy becomes the new first one.
        assert!(!d.update(true, ms(700)));
        assert!(d.update(true, ms(1_000)));
        // Holding Ctrl+C: auto-repeat copies every 33 ms never trigger.
        let mut held = DoubleClipboard::new(350);
        assert!((0..30).all(|i| !held.update(true, ms(3_000 + i * 33))));
        // A copy without Ctrl (menu, own app) breaks the pair.
        assert!(!d.update(true, ms(2_000)));
        assert!(!d.update(false, ms(2_100)));
        assert!(!d.update(true, ms(2_200)));
    }
    #[test]
    fn repeat_timeout_ctrl_and_intervening_keys() {
        let t = Instant::now();
        let mut d = DoubleCopy::new(350);
        assert!(!d.event(true, true, true, t));
        assert!(!d.event(true, true, true, t + Duration::from_millis(80)));
        d.event(true, false, true, t);
        assert!(d.event(true, true, true, t + Duration::from_millis(350)));
        d.event(true, false, true, t);
        assert!(!d.event(true, true, true, t + Duration::from_millis(400)));
        d.event(true, false, true, t);
        assert!(!d.event(true, true, true, t + Duration::from_millis(751)));
        d.event(true, false, true, t);
        d.event(false, true, true, t);
        assert!(!d.event(true, true, true, t + Duration::from_millis(760)));
        d.event(true, false, true, t);
        assert!(!d.event(true, true, false, t + Duration::from_millis(770)));
    }
}
