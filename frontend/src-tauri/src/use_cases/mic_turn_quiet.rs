use crate::domain::{TurnLevelTracker, TurnQuietState, QUIET_RMS_F32, SPEAK_ACTIVITY_THRESHOLD, SPEECH_WINDOW_FRAMES, QUIET_RMS_DBFS};

/// Pure decision: should an OS-level toast be shown for a quiet-turn event?
///
/// OS toast requires all three: user consent AND system permission AND the
/// per-event preference `show_quiet_mic_notification`. No in-app chip exists
/// in this replacement — the notification is OS-native only.
pub fn should_show_os_notification(
    consent_given: bool,
    system_permission_granted: bool,
    show_quiet_mic_notification: bool,
) -> bool {
    consent_given && system_permission_granted && show_quiet_mic_notification
}

/// Abstraction over Tauri/notification emission so the use case stays testable
/// without a real Tauri runtime.
pub trait MicTurnQuietEventEmitter: Send + Sync + 'static {
    /// Always fired once per meeting on Active → Quiet crossing — NOT consent-gated (Tauri event).
    fn emit_mic_turn_quiet(&self, device_name: &str, rms_level: f32, threshold_db: f32, timestamp: u64);

    /// Always fired once per meeting on Quiet → Active recovery — NOT consent-gated (Tauri event).
    fn emit_mic_turn_recovered(&self, device_name: &str);

    /// Fired only when `should_show_os_notification` is true — OS toast.
    fn show_os_notification(&self, device_name: &str);
}

/// Application service that drives the turn-aware quiet detection use case.
///
/// Hooks into the domain detector (`TurnLevelTracker`) and translates its
/// state transitions into Tauri events / OS notifications.
///
/// State transitions it detects:
/// - Active → Quiet   (window full AND avg_rms < QUIET_RMS_F32): emit `mic-turn-quiet` once per meeting
/// - Quiet → Active   (window full AND avg_rms >= QUIET_RMS_F32): emit `mic-turn-recovered`
///
/// The `notified_once` flag suppresses re-firing within a meeting: after a
/// `mic-turn-quiet` is emitted, further quiet-state checks are suppressed until
/// `phase === 'Idle'` (recording stopped) or `meeting-ended` fires (recording does not auto-stop on meeting-ended).
pub struct MicTurnQuietUseCase<E: MicTurnQuietEventEmitter> {
    /// Emitter for events/notifications (mocked in tests)
    emitter: E,

    /// The pure domain tracker
    tracker: TurnLevelTracker,

    /// The previous TurnQuietState, to detect transitions
    last_state: TurnQuietState,

    /// Once-per-meeting suppression flag
    notified_once: bool,
}

impl<E: MicTurnQuietEventEmitter> MicTurnQuietUseCase<E> {
    /// Create a new use case instance.
    pub fn new(emitter: E) -> Self {
        Self {
            emitter,
            tracker: TurnLevelTracker::new(),
            last_state: TurnQuietState::Uninitialized,
            notified_once: false,
        }
    }

    /// Process one 100 ms frame of mic-level RMS data.
    ///
    /// Args:
    /// - `rms`: Root Mean Square of the audio frame (0.0 to 1.0 linear scale)
    /// - `_frame_idx`: Frame index (monotonically increasing; unused by turn tracker)
    /// - `device_name`: Name of the microphone device (passed through to events)
    ///
    /// Returns the TurnQuietState after processing this frame.
    pub fn process_frame(
        &mut self,
        rms: f32,
        _frame_idx: u64,
        device_name: &str,
    ) -> TurnQuietState {
        // Process frame through tracker
        let new_state = self.tracker.process_frame(rms, rms > SPEAK_ACTIVITY_THRESHOLD);
        
        // Emit events if needed
        if new_state == TurnQuietState::Quiet && !self.notified_once {
            // Emit in-app event (not consent-gated)
            self.emitter.emit_mic_turn_quiet(device_name, rms, QUIET_RMS_DBFS, 0);
            
            // OS toast: gating is delegated to the facade->manager layer, which
            // reads real user settings (consent, permission, preference).
            self.emitter.show_os_notification(device_name);
            
            self.notified_once = true;
        } 
        else if new_state == TurnQuietState::Active && self.last_state == TurnQuietState::Quiet {
            // Recovery transition Quiet → Active: emit mic-turn-recovered once per meeting.
            // The suppression flag stays set until Idle/meeting-ended fires.
            self.emitter.emit_mic_turn_recovered(device_name);
        }
        
        self.last_state = new_state;
        new_state
    }

    /// Reset the tracker for a new meeting session
    pub fn reset(&mut self) {
        self.tracker.reset();
        self.last_state = TurnQuietState::Uninitialized;
        self.notified_once = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{TurnQuietState, QUIET_RMS_F32, SPEAK_ACTIVITY_THRESHOLD, SPEECH_WINDOW_FRAMES};

    #[test]
    fn only_speech_frames_enter_window() {
        let mut tracker = TurnLevelTracker::new();

        // Feed 10 speech frames then 10 silence frames — silence frames never enter window
        for rms in [0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1] {
            tracker.process_frame(rms, true);
        }
        // Not enough frames yet — state is Uninitialized
        assert_eq!(tracker.speech_frame_count(), 10);

        // Silence frames don't count toward window
        for _ in 0..20 {
            tracker.process_frame(0.0001, false);
        }
        assert_eq!(tracker.speech_frame_count(), 10);
    }

    #[test]
    fn window_full_with_below_threshold_frames_triggers_quiet() {
        let mut tracker = TurnLevelTracker::new();
        let below = QUIET_RMS_F32 * 0.5;

        // Fill window exactly
        for i in 0..SPEECH_WINDOW_FRAMES {
            let state = tracker.process_frame(below, true);
            if i == SPEECH_WINDOW_FRAMES - 1 {
                assert_eq!(state, TurnQuietState::Quiet);
            }
        }
    }

    #[test]
    fn window_full_with_above_threshold_frames_stays_active() {
        let mut tracker = TurnLevelTracker::new();
        let above = QUIET_RMS_F32 * 2.0;

        for _ in 0..SPEECH_WINDOW_FRAMES {
            let state = tracker.process_frame(above, true);
        }
        assert_eq!(tracker.process_frame(above, true), TurnQuietState::Active);
    }

    #[test]
    fn silence_frames_never_count() {
        let mut tracker = TurnLevelTracker::new();
        for _ in 0..10 {
            tracker.process_frame(0.1, true); // speech
        }
        for _ in 0..20 {
            tracker.process_frame(0.0001, false); // silence
        }
        assert_eq!(tracker.speech_frame_count(), 10);
    }

    #[test]
    fn quiet_threshold_constant_sanity() {
        assert!(QUIET_RMS_F32 > 0.0);
        assert!(QUIET_RMS_F32 < 0.1);
        assert!(QUIET_RMS_F32 > SPEAK_ACTIVITY_THRESHOLD);
    }
}

/// Exhaustive 8-permutation truth table for the OS-toast gate:
/// OS toast requires all three flags (consent AND permission AND preference).
/// The in-app event is NOT gated (emitter contract above).
#[test]
fn os_notification_gate_truth_table() {
    for consent in [false, true] {
        for permission in [false, true] {
            for pref in [false, true] {
                let expected = consent && permission && pref;
                assert_eq!(
                    should_show_os_notification(consent, permission, pref),
                    expected,
                    "consent={} permission={} pref={}",
                    consent, permission, pref
                );
            }
        }
    }
}

/// All-False combination must suppress the OS toast even if the meeting is in a quiet state.
#[test]
fn os_notification_all_flags_false_suppresses() {
    assert!(!should_show_os_notification(false, false, false));
}

/// All-True combination must allow the OS toast.
#[test]
fn os_notification_all_flags_true_allows() {
    assert!(should_show_os_notification(true, true, true));
}

/// Gate is a conjunction: each individual false must suppress.
#[test]
fn os_notification_each_flag_false_suppresses() {
    assert!(!should_show_os_notification(false, true, true));
    assert!(!should_show_os_notification(true, false, true));
    assert!(!should_show_os_notification(true, true, false));
}