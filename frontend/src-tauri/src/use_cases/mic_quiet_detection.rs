use crate::domain::{MicQuietDetector, QuietState};

/// Pure decision: should an OS-level toast be shown for a quiet mic event?
///
/// OS toast requires all three: user consent AND system permission AND the
/// per-event preference `show_quiet_mic_notification`. The in-app Tauri event
/// (and thus the amber chip) is NOT gated — it is emitted regardless, because
/// the user has already consented to mic access by starting recording.
pub fn should_show_os_notification(
    consent_given: bool,
    system_permission_granted: bool,
    show_quiet_mic_notification: bool,
) -> bool {
    consent_given && system_permission_granted && show_quiet_mic_notification
}

/// Abstraction over Tauri/notification emission so the use case stays testable
/// without a real Tauri runtime.
pub trait MicQuietEventEmitter: Send + Sync + 'static {
    /// Always fired for in-app UI (the amber chip) — NOT consent-gated.
    fn emit_mic_level_low(&self, device_name: &str, rms_level: f32, threshold_db: f32, timestamp: u64);

    /// Always fired on recovery — NOT consent-gated.
    fn emit_mic_level_recovered(&self, device_name: &str);

    /// Fired only when `should_show_os_notification` is true — OS toast.
    fn show_os_notification(&self, device_name: &str);
}

/// Application service that drives the microphone quiet detection use case.
///
/// Hooks into the domain detector (`MicQuietDetector`) and translates its
/// state transitions into Tauri events / OS notifications.
///
/// State transitions it detects:
/// - Normal → Quiet   (150 consecutive frames below gate floor): emit `mic-level-low`
/// - Quiet → Normal   (300 consecutive frames above gate floor): emit `mic-level-recovered`
pub struct MicQuietDetectionUseCase<E: MicQuietEventEmitter> {
    /// Emitter for events/notifications (mocked in tests)
    emitter: E,

    /// The pure domain state machine
    detector: MicQuietDetector,

    /// The previous QuietState, to detect transitions
    last_state: QuietState,

    /// Consent given by user
    consent_given: bool,

    /// System permission granted
    system_permission_granted: bool,

    /// Per-event preference `show_quiet_mic_notification` (default true)
    show_quiet_mic_notification: bool,
}

impl<E: MicQuietEventEmitter> MicQuietDetectionUseCase<E> {
    /// Create a new use case instance.
    pub fn new(emitter: E) -> Self {
        Self {
            emitter,
            detector: MicQuietDetector::new(),
            last_state: QuietState::Uninitialized,
            consent_given: true,
            system_permission_granted: true,
            show_quiet_mic_notification: true,
        }
    }

    /// Process a single audio frame with RMS value.
    ///
    /// Returns the QuietState after processing this frame.
    pub fn process_frame(&mut self, rms: f32, _frame_idx: u64, device_name: &str) -> QuietState {
        let new_state = self.detector.process_frame(rms, _frame_idx);

        // Detect state transitions
        match (self.last_state, new_state) {
            (QuietState::Normal, QuietState::Quiet) => {
                // Mic entered the quiet state
                let gate_floor = self.detector.gate_floor();
                let threshold_db = if gate_floor > 0.0 {
                    20.0 * gate_floor.log10()
                } else {
                    -60.0
                };
                let timestamp = chrono::Utc::now().timestamp_millis() as u64;

                // Always emit the in-app Tauri event (chip appears)
                self.emitter
                    .emit_mic_level_low(device_name, rms, threshold_db, timestamp);

                // OS toast is gated by consent ∧ permission ∧ preference
                if should_show_os_notification(
                    self.consent_given,
                    self.system_permission_granted,
                    self.show_quiet_mic_notification,
                ) {
                    self.emitter.show_os_notification(device_name);
                }
            }
            (QuietState::Quiet, QuietState::Normal) => {
                // Mic recovered after re-arm window
                self.emitter.emit_mic_level_recovered(device_name);
            }
            _ => {}
        }

        self.last_state = new_state;
        new_state
    }

    /// Get whether the amber chip should be visible in RecordingStatusBar.
    pub fn is_chip_visible(&self) -> bool {
        matches!(self.last_state, QuietState::Quiet)
    }

    /// Whether OS toast notifications are enabled for this use case
    pub fn should_show_notification(&self) -> bool {
        self.show_quiet_mic_notification
    }

    /// Set the notification preference (`show_quiet_mic_notification`)
    pub fn set_notification_preference(&mut self, enabled: bool) {
        self.show_quiet_mic_notification = enabled;
    }

    /// Set consent state
    pub fn set_consent_given(&mut self, given: bool) {
        self.consent_given = given;
    }

    /// Set system permission state
    pub fn set_system_permission_granted(&mut self, granted: bool) {
        self.system_permission_granted = granted;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Mock emitter that records calls
    #[derive(Default)]
    struct MockEmitter {
        low_calls: Mutex<Vec<(String, f32, f32, u64)>>,
        recovered_calls: Mutex<Vec<String>>,
        os_calls: Mutex<Vec<String>>,
    }

    impl MicQuietEventEmitter for MockEmitter {
        fn emit_mic_level_low(&self, device_name: &str, rms_level: f32, threshold_db: f32, timestamp: u64) {
            self.low_calls.lock().unwrap().push((device_name.to_string(), rms_level, threshold_db, timestamp));
        }
        fn emit_mic_level_recovered(&self, device_name: &str) {
            self.recovered_calls.lock().unwrap().push(device_name.to_string());
        }
        fn show_os_notification(&self, device_name: &str) {
            self.os_calls.lock().unwrap().push(device_name.to_string());
        }
    }

    /// Helper: feed `n` frames of the given RMS. Returns nothing; caller inspects emitter.
    fn feed(uc: &mut MicQuietDetectionUseCase<MockEmitter>, rms: f32, n: u64) {
        for i in 0..n {
            let _ = uc.process_frame(rms, i, "mic");
        }
    }

    /// Seed the baseline with a loud frame, then feed `n` quiet frames.
    fn seed_and_feed_quiet(uc: &mut MicQuietDetectionUseCase<MockEmitter>, n: u64) {
        // Seed with a loud frame so the detector leaves Uninitialized.
        let _ = uc.process_frame(0.5, 0, "mic");
        // Quiet frames: RMS 0.0005 is well below gate floor (0.05 for baseline 0.5).
        for i in 0..n {
            let _ = uc.process_frame(0.0005, i + 1, "mic");
        }
    }

    #[test]
    fn test_default_notification_on() {
        let uc = MicQuietDetectionUseCase::new(MockEmitter::default());
        assert!(uc.should_show_notification());
    }

    #[test]
    fn test_notification_preference_toggle() {
        let mut uc = MicQuietDetectionUseCase::new(MockEmitter::default());
        uc.set_notification_preference(false);
        assert!(!uc.should_show_notification());
        uc.set_notification_preference(true);
        assert!(uc.should_show_notification());
    }

    #[test]
    fn test_os_gating_matrix() {
        assert!(!should_show_os_notification(false, true, true));
        assert!(!should_show_os_notification(true, false, true));
        assert!(!should_show_os_notification(false, false, true));
        assert!(!should_show_os_notification(true, true, false));
        assert!(should_show_os_notification(true, true, true));
    }

    #[test]
    fn test_no_events_until_quiet() {
        let mut uc = MicQuietDetectionUseCase::new(MockEmitter::default());
        let _ = uc.process_frame(0.5, 0, "mic");
        assert!(!uc.is_chip_visible());
        assert!(uc.emitter.low_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn test_normal_to_quiet_emits_once() {
        let mut uc = MicQuietDetectionUseCase::new(MockEmitter::default());
        // Seed, then 150 quiet frames → Quiet.
        seed_and_feed_quiet(&mut uc, 150);
        assert!(uc.is_chip_visible());
        assert_eq!(uc.emitter.low_calls.lock().unwrap().len(), 1, "mic-level-low emitted exactly once");
    }

    #[test]
    fn test_no_double_low_event() {
        let mut uc = MicQuietDetectionUseCase::new(MockEmitter::default());
        seed_and_feed_quiet(&mut uc, 150);
        let low_count = uc.emitter.low_calls.lock().unwrap().len();
        // Keep feeding quiet frames while in Quiet — no new events.
        for i in 0..200 {
            let _ = uc.process_frame(0.0005, i, "mic");
        }
        let low_count_after = uc.emitter.low_calls.lock().unwrap().len();
        assert_eq!(low_count_after, low_count, "no duplicate mic-level-low events while quiet");
    }

    #[test]
    fn test_recovery_emits_recovered() {
        let mut uc = MicQuietDetectionUseCase::new(MockEmitter::default());
        seed_and_feed_quiet(&mut uc, 150);
        assert!(uc.is_chip_visible());

        // Re-arm: 300 above-threshold frames.
        for i in 0..300 {
            let _ = uc.process_frame(0.5, i, "mic");
        }

        assert!(!uc.is_chip_visible());
        assert!(!uc.emitter.recovered_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn test_consent_gate_suppresses_os_toast() {
        let mut uc = MicQuietDetectionUseCase::new(MockEmitter::default());
        uc.set_consent_given(false);

        seed_and_feed_quiet(&mut uc, 150);

        assert!(!uc.emitter.low_calls.lock().unwrap().is_empty(), "in-app event fired even without consent");
        assert!(uc.emitter.os_calls.lock().unwrap().is_empty(), "no OS toast without consent");
    }
}
