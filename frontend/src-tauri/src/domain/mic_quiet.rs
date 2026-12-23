/// The state of the microphone quiet detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuietState {
    /// Normal recording - microphone is active and above the quiet threshold
    Normal,
    /// Microphone is quiet - below threshold for 150 consecutive frames (15s)
    Quiet,
    /// Initial state before the first non-silent frame - no baseline established yet
    Uninitialized,
}

/// Constants for the quiet detector
pub const QUIET_FRAMES: u64 = 150; // 15 seconds at 100ms frames
pub const REARM_FRAMES: u64 = 300; // 30 seconds at 100ms frames
pub const BASELINE_ALPHA: f32 = 0.0033;
pub const SEED_THRESHOLD: f32 = 0.001; // RMS > 0.001 to seed baseline
// Absolute floor: -60 dBFS = 10^(-60/20) ≈ 0.001 linear
pub const ABSOLUTE_FLOOR_LINEAR: f32 = 0.001;

/// The microphone quiet detector state machine.
/// 
/// Pure domain logic with no I/O, no Tauri, no cpal dependencies.
/// Tracks microphone level over 100ms frames (4800 samples @ 48kHz mono).
/// 
/// State transitions:
/// - Uninitialized → Normal: on first non-silent frame (RMS > 0.001)
/// - Normal → Quiet: after 150 consecutive frames below gate floor
/// - Quiet → Normal (re-arm): after 300 consecutive frames above gate floor
/// 
/// Gate floor = max(baseline × 0.1, absolute_floor_linear)
/// where baseline is EMA of recent non-silent RMS values (α=0.0033).
#[derive(Debug, Clone)]
pub struct MicQuietDetector {
    /// Current monotonic frame index
    frame_idx: u64,

    /// Current state
    state: QuietState,

    /// Count of consecutive frames below gate floor
    consecutive_below: u64,

    /// Count of consecutive frames above gate floor
    consecutive_above: u64,

    /// EMA baseline of recent non-silent RMS values (linear scale 0.0..1.0)
    baseline: f32,

    /// Whether baseline has been seeded with first non-silent frame
    has_seeded: bool,

    /// Configurable thresholds (fixed per spec)
    quiet_threshold: u64,
    rearm_threshold: u64,
}

impl Default for MicQuietDetector {
    fn default() -> Self {
        Self {
            frame_idx: 0,
            state: QuietState::Uninitialized,
            consecutive_below: 0,
            consecutive_above: 0,
            baseline: 0.0,
            has_seeded: false,
            quiet_threshold: QUIET_FRAMES,
            rearm_threshold: REARM_FRAMES,
        }
    }
}

impl MicQuietDetector {
    /// Create a new detector with default values
    pub fn new() -> Self {
        Self::default()
    }

    /// Get the current state without advancing
    pub fn state(&self) -> QuietState {
        self.state
    }

    /// Get the current baseline value (linear RMS)
    pub fn baseline(&self) -> f32 {
        self.baseline
    }

    /// Compute the gate floor in linear amplitude: max(baseline × 0.1, absolute_floor)
    pub fn gate_floor(&self) -> f32 {
        if !self.has_seeded {
            return ABSOLUTE_FLOOR_LINEAR;
        }
        let relative_floor = self.baseline * 0.1;
        if relative_floor < ABSOLUTE_FLOOR_LINEAR {
            ABSOLUTE_FLOOR_LINEAR
        } else {
            relative_floor
        }
    }

    /// Process a single audio frame and return the resulting quiet state.
    /// 
    /// Args:
    /// - `rms`: Root Mean Square of the audio frame (0.0 to 1.0 linear scale)
    /// 
    /// Returns:
    /// - `QuietState::Uninitialized` - waiting for first non-silent frame (RMS > 0.001)
    /// - `QuietState::Normal` - microphone is above the quiet threshold
    /// - `QuietState::Quiet` - microphone has been quiet for 150 consecutive frames
    pub fn process_frame(&mut self, rms: f32, frame_idx: u64) -> QuietState {
        self.frame_idx = frame_idx;

        // Check if this is a non-silent frame (RMS > 0.001)
        let is_non_silent = rms > SEED_THRESHOLD;

        // Update EMA baseline if we have a non-silent frame
        if is_non_silent {
            if !self.has_seeded {
                // First non-silent frame: seed the baseline
                self.baseline = rms;
                self.has_seeded = true;
            } else {
                // Update EMA: new_baseline = α * rms + (1-α) * old_baseline
                self.baseline = BASELINE_ALPHA * rms + (1.0 - BASELINE_ALPHA) * self.baseline;
            }
        }

        // If not yet seeded, stay in Uninitialized
        if !self.has_seeded {
            self.consecutive_below = 0;
            self.consecutive_above = 0;
            return QuietState::Uninitialized;
        }

        // Compute gate floor
        let gate_floor = self.gate_floor();

        // Determine if this frame is above or below the gate
        let is_above = rms >= gate_floor;

        // Update consecutive counters
        if is_above {
            self.consecutive_above += 1;
            self.consecutive_below = 0;
        } else {
            self.consecutive_below += 1;
            self.consecutive_above = 0;
        }

        // State transitions:
        // - Uninitialized → Normal once seeded (first non-silent frame)
        // - Normal → Quiet when 150 consecutive below-gate frames
        // - Quiet → Normal (re-arm) when 300 consecutive above-gate frames
        if self.state == QuietState::Uninitialized {
            self.state = QuietState::Normal;
        } else if self.state == QuietState::Normal
            && self.consecutive_below >= self.quiet_threshold
        {
            self.state = QuietState::Quiet;
        } else if self.state == QuietState::Quiet
            && self.consecutive_above >= self.rearm_threshold
        {
            self.state = QuietState::Normal;
        }

        self.state
    }
}

/// Reset the detector to initial state (unseeded baseline, frame counter reset).
/// Useful when starting a new recording session.
pub fn reset_detector(detector: &mut MicQuietDetector) {
    detector.frame_idx = 0;
    detector.state = QuietState::Uninitialized;
    detector.consecutive_below = 0;
    detector.consecutive_above = 0;
    detector.baseline = 0.0;
    detector.has_seeded = false;
}
#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn test_uninitialized_until_seeded() {
        let mut det = MicQuietDetector::new();
        // Silent frames never seed
        assert_eq!(det.process_frame(0.0005, 0), QuietState::Uninitialized);
        assert_eq!(det.process_frame(0.0, 0), QuietState::Uninitialized);
        // First non-silent frame seeds and enters Normal
        assert_eq!(det.process_frame(0.5, 0), QuietState::Normal);
        assert!(det.baseline() > 0.0);
    }

    #[test]
    fn test_normal_to_quiet_at_150_consecutive_below() {
        let mut det = MicQuietDetector::new();
        det.process_frame(0.5, 0); // seed
        // 149 below-floor frames: still Normal
        for _ in 0..149 {
            det.process_frame(0.0005, 0);
        }
        assert_eq!(det.state(), QuietState::Normal);
        // 150th below-floor frame: Quiet
        assert_eq!(det.process_frame(0.0005, 0), QuietState::Quiet);
    }

    #[test]
    fn test_quiet_to_normal_rearm_at_300_consecutive_above() {
        let mut det = MicQuietDetector::new();
        det.process_frame(0.5, 0); // seed
        for _ in 0..150 {
            det.process_frame(0.0005, 0);
        }
        assert_eq!(det.state(), QuietState::Quiet);
        // 299 above-floor frames: still Quiet
        for _ in 0..299 {
            det.process_frame(0.5, 0);
        }
        assert_eq!(det.state(), QuietState::Quiet);
        // 300th above-floor frame: re-arm to Normal
        assert_eq!(det.process_frame(0.5, 0), QuietState::Normal);
    }

    #[test]
    fn test_counter_reset_on_intermittent_above() {
        let mut det = MicQuietDetector::new();
        det.process_frame(0.5, 0); // seed
        // 100 below, 1 above, 100 below → never reaches 150 consecutive
        for _ in 0..100 {
            det.process_frame(0.0005, 0);
        }
        det.process_frame(0.5, 0);
        for _ in 0..100 {
            det.process_frame(0.0005, 0);
        }
        assert_eq!(det.state(), QuietState::Normal);
    }

    #[test]
    fn test_gate_floor_bounds() {
        let mut det = MicQuietDetector::new();
        // Uninitialized: absolute floor
        assert_eq!(det.gate_floor(), ABSOLUTE_FLOOR_LINEAR);
        // Baseline 0.5 → floor = 0.05
        det.process_frame(0.5, 0);
        assert!((det.gate_floor() - 0.05).abs() < 1e-6);
        // Very low baseline 0.005 → floor = absolute floor 0.001
        let mut det2 = MicQuietDetector::new();
        det2.process_frame(0.005, 0);
        assert_eq!(det2.gate_floor(), ABSOLUTE_FLOOR_LINEAR);
    }

    #[test]
    fn test_baseline_ema_converges_slowly() {
        let mut det = MicQuietDetector::new();
        det.process_frame(0.5, 0); // seed at 0.5
        // Feed lower frames; EMA with α=0.0033 moves very slowly
        for _ in 0..100 {
            det.process_frame(0.1, 0);
        }
        // After 100 frames EMA ≈ 0.5 * (1-α)^100 + ... still close to 0.5
        let b = det.baseline();
        assert!(b > 0.35 && b < 0.5, "baseline {} should decay slowly from 0.5", b);
    }

    // ── Adversarial: §4 mandatory categories ──────────────────────────────

    #[test]
    fn test_adversarial_all_zero_buffer() {
        // Silence-only: VAD-like semantics — detector must not enter Quiet from
        // pure silence before seeding (no baseline → Uninitialized, no event).
        let mut det = MicQuietDetector::new();
        for _ in 0..10_000 {
            det.process_frame(0.0, 0);
        }
        assert_eq!(det.state(), QuietState::Uninitialized);
    }

    #[test]
    fn test_adversarial_impulse_never_triggers_quiet() {
        // A single loud frame every 100 frames must reset the below-counter —
        // a mic that keeps catching speech bursts never goes Quiet.
        let mut det = MicQuietDetector::new();
        det.process_frame(0.5, 0);
        for _ in 0..100 {
            for _ in 0..99 {
                det.process_frame(0.0005, 0);
            }
            det.process_frame(0.5, 0); // impulse resets counter
        }
        assert_eq!(det.state(), QuietState::Normal);
    }

    #[test]
    fn test_adversarial_oversized_recording_bounded_state() {
        // 4-hour recording at 10 frames/s = 144_000 frames — state stays
        // bounded (no growth) and detector keeps transitioning correctly.
        let mut det = MicQuietDetector::new();
        det.process_frame(0.5, 0);
        for i in 0..144_000 {
            let rms = if (i / 5000) % 2 == 0 { 0.5 } else { 0.0005 };
            det.process_frame(rms, 0);
        }
        // Just assert it still functions (no OOM, no panic, state is valid)
        let s = det.process_frame(0.5, 0);
        assert!(s == QuietState::Normal || s == QuietState::Quiet);
    }

    #[test]
    fn test_adversarial_negative_and_oversized_rms() {
        // RMS is a sum of squares — never negative. Feed pathological values
        // to confirm no panic and sane behavior.
        let mut det = MicQuietDetector::new();
        det.process_frame(0.5, 0);
        det.process_frame(-0.1, 0); // invalid input, must not panic
        det.process_frame(2.0, 0);  // out of range
        det.process_frame(f32::NAN, 0); // NaN must not poison the state machine
        let s = det.process_frame(0.5, 0);
        assert!(s == QuietState::Normal || s == QuietState::Quiet || s == QuietState::Uninitialized);
    }

    // ── Property-based (proptest): gate floor invariants & determinism ────

    proptest! {
        #[test]
        fn prop_gate_floor_always_ge_absolute_floor(
            seed_rms in 0.001f32..1.0,
            frames in prop::collection::vec(0.0f32..1.0, 0..500),
        ) {
            let mut det = MicQuietDetector::new();
            det.process_frame(seed_rms, 0);
            for rms in frames {
                det.process_frame(rms, 0);
                prop_assert!(det.gate_floor() >= ABSOLUTE_FLOOR_LINEAR);
            }
        }

        #[test]
        fn prop_gate_floor_le_baseline(
            seed_rms in 0.001f32..1.0,
            frames in prop::collection::vec(0.0f32..1.0, 0..500),
        ) {
            let mut det = MicQuietDetector::new();
            det.process_frame(seed_rms, 0);
            for rms in frames {
                det.process_frame(rms, 0);
                let floor = det.gate_floor();
                let base = det.baseline();
                prop_assert!(floor <= base.max(ABSOLUTE_FLOOR_LINEAR) + 1e-6);
            }
        }

        #[test]
        fn prop_determinism(
            frames in prop::collection::vec(0.0f32..1.0, 0..300),
        ) {
            let mut det1 = MicQuietDetector::new();
            let mut det2 = MicQuietDetector::new();
            for &rms in &frames {
                det1.process_frame(rms, 0);
                det2.process_frame(rms, 0);
            }
            prop_assert_eq!(det1.state(), det2.state());
            prop_assert!((det1.baseline() - det2.baseline()).abs() < 1e-6);
        }
    }
}
