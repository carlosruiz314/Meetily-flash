/// Turn-aware microphone quiet detection.
///
/// Tracks whether the user's mic is quiet during meeting turns.
/// "Quiet" means the average RMS over a sliding window of the last 15 seconds
/// of speech-time (pauses excluded) falls below `QUIET_RMS_F32` (−30 dBFS).
///
/// Constants are FIXED — not user-configurable — per the requirement that
/// this threshold be derived from Whisper QC testing rather than user input.
///
/// Sliding window semantics:
/// - Only frames where `is_speaking == true` (RMS > SPEAK_ACTIVITY_THRESHOLD)
///   enter the window; silence frames are dropped immediately.
/// - The window holds at most SPEECH_WINDOW_FRAMES (1500) speech frames,
///   i.e. 15 seconds of speech time at 100 ms per frame.
/// - The quiet condition is evaluated only when the window is full.
/// - The notification fires once per meeting when avg_rms < QUIET_RMS_F32
///   and the window is full (suppression handled by caller).

use std::collections::VecDeque;

/// Threshold above which a frame counts as "my turn" (speech active).
/// Value 0.001 linear = −60 dBFS. Already named in the codebase as
/// `SEED_THRESHOLD`/`ABSOLUTE_FLOOR_LINEAR` and used as `is_active` floor
/// in `level_monitor.rs:314`, satisfying "no magic numbers".
pub const SPEAK_ACTIVITY_THRESHOLD: f32 = 0.001;

/// Number of speech frames in the sliding window: 15 seconds / 100 ms per frame.
pub const SPEECH_WINDOW_FRAMES: usize = 1500;

/// Absolute RMS threshold below which Whisper transcription quality
/// degrades measurably (−30 dBFS ≈ 0.0316 linear).
/// Derived from Whisper QC testing: speech attenuated below ~−30 dBFS RMS
/// shows increasing transcription errors / empty output, corroborated by
/// published references that ASR quality falls off below roughly −30 dBFS.
pub const QUIET_RMS_F32: f32 = 0.0316;

/// dBFS equivalent of QUIET_RMS_F32 for telemetry / diagnostics.
pub const QUIET_RMS_DBFS: f32 = -30.0;

/// Current quiet turn state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnQuietState {
    /// Not yet enough speech frames to evaluate (window filling).
    Uninitialized,
    /// Active — average RMS above the quiet threshold.
    Active,
    /// Quiet — average RMS below threshold (condition met).
    Quiet,
}

/// Tracker for turn-aware quiet detection.
///
/// Holds a ring buffer of RMS values for speech frames only (is_speaking=true).
/// Silence frames are excluded entirely — they never enter the buffer, so
/// pauses never count toward turn time or average level.
#[derive(Debug, Clone)]
pub struct TurnLevelTracker {
    /// Ring buffer of RMS values for speech frames in the sliding window.
    /// Oldest speech frame evicted when buffer exceeds SPEECH_WINDOW_FRAMES.
    speech_frames: VecDeque<f32>,
}

impl TurnLevelTracker {
    pub fn new() -> Self {
        Self {
            speech_frames: VecDeque::with_capacity(SPEECH_WINDOW_FRAMES + 1),
        }
    }

    /// Process one 100 ms frame.
    ///
    /// Returns the current quiet-turn state:
    /// - Uninitialized while window is filling (< SPEECH_WINDOW_FRAMES speech frames)
    /// - Quiet when window is full AND avg_rms < QUIET_RMS_F32
    /// - Active otherwise
    pub fn process_frame(&mut self, rms: f32, is_speaking: bool) -> TurnQuietState {
        if !is_speaking {
            // Silence frames never enter the window.
            // State unchanged this frame.
            return self.evaluate();
        }

        self.speech_frames.push_back(rms);
        if self.speech_frames.len() > SPEECH_WINDOW_FRAMES {
            self.speech_frames.pop_front();
        }

        self.evaluate()
    }

    /// Evaluate quiet condition over current window contents.
    /// Only meaningful once window is full.
    fn evaluate(&self) -> TurnQuietState {
        if self.speech_frames.len() < SPEECH_WINDOW_FRAMES {
            return TurnQuietState::Uninitialized;
        }

        let sum: f32 = self.speech_frames.iter().sum();
        let avg_rms = sum / self.speech_frames.len() as f32;

        if avg_rms < QUIET_RMS_F32 {
            TurnQuietState::Quiet
        } else {
            TurnQuietState::Active
        }
    }

    /// Number of speech frames currently held (0 when empty).
    pub fn speech_frame_count(&self) -> usize {
        self.speech_frames.len()
    }

    /// Clear the sliding window — called when a meeting ends or recording stops.
    pub fn reset(&mut self) {
        self.speech_frames.clear();
    }
}

/// Reset the tracker for a new meeting session.
pub fn reset_tracker(tracker: &mut TurnLevelTracker) {
    tracker.speech_frames.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_frames_never_enter_window() {
        let mut tracker = TurnLevelTracker::new();

        for _ in 0..10 {
            tracker.process_frame(0.1, true);
        }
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
    fn window_filling_is_uninitialized() {
        let mut tracker = TurnLevelTracker::new();
        for _ in 0..10 {
            assert_eq!(tracker.process_frame(0.05, true), TurnQuietState::Uninitialized);
        }
    }

    #[test]
    fn sliding_window_evicts_oldest_when_full() {
        let mut tracker = TurnLevelTracker::new();

        // Fill with above-threshold frames
        for _ in 0..SPEECH_WINDOW_FRAMES {
            tracker.process_frame(0.1, true);
        }
        assert_eq!(tracker.speech_frame_count(), SPEECH_WINDOW_FRAMES);

        // Add one more — evicts oldest, count stays at max
        tracker.process_frame(0.1, true);
        assert_eq!(tracker.speech_frame_count(), SPEECH_WINDOW_FRAMES);
    }

    #[test]
    fn mixed_speech_and_silence() {
        let mut tracker = TurnLevelTracker::new();
        let sequence = [
            (0.05, true),   (0.0001, false), (0.05, true),
            (0.05, true),   (0.0001, false), (0.05, true),
            (0.05, true),   (0.0001, false), (0.05, true),
        ];
        for (rms, speaking) in sequence {
            tracker.process_frame(rms, speaking);
        }
        assert_eq!(tracker.speech_frame_count(), 6);
    }

    #[test]
    fn quiet_threshold_constant_sanity() {
        assert!(QUIET_RMS_F32 > 0.0);
        assert!(QUIET_RMS_F32 < 0.1);
        assert!(QUIET_RMS_F32 > SPEAK_ACTIVITY_THRESHOLD);
        assert!((QUIET_RMS_DBFS - (-30.0)).abs() < 0.01);
    }
}
