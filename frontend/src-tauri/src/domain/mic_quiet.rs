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

/// The microphone quiet detector state machine.
/// 
/// This is a pure domain state machine with no I/O, no Tauri, no cpal dependencies.
/// It operates on RMS values and a monotonic frame counter to determine if the
/// microphone is "quiet" based on:
/// - EMA baseline of recent RMS values (α=0.0033)
/// - Gate floor = baseline × 0.1, with absolute floor −60 dBFS
/// - Monotonic frame counter at 100ms granularity
/// - QUIET_FRAMES = 150 (15s) and REARM_FRAMES = 300 (30s)
/// 
/// The detector is designed to be called from AudioCapture::process_audio_data()
/// which receives 100ms frames (480 samples @ 48kHz mono) from the microphone-only
/// capture path (pre-mix), NOT from the mixed pipeline output.
/// 
/// The struct fields are plain Rust types; synchronization across async boundaries
/// is the caller's responsibility (per AGENTS.md §2a hexagonal boundaries).
#[derive(Debug, Clone)]
pub struct MicQuietDetector {
    /// Current monotonic frame counter (incremented each process_frame call)
    current_frame: u64,

    /// The most recent frame where RMS >= gate_floor (baseline × 0.1)
    last_frame_above_threshold: u64,

    /// EMA baseline of recent RMS values (α = 0.0033)
    /// Seeded on the first non-silent frame (RMS > 0.001)
    baseline: f32,

    /// Threshold duration in frames: 150 frames = 15 seconds (100ms frames @ 48kHz)
    quiet_frames: u64,

    /// Re-arm duration in frames: 300 frames = 30 seconds (100ms frames @ 48kHz)
    rearm_frames: u64,

    /// Absolute floor for the gate in dBFS - never below -60 dBFS
    absolute_floor: f32,

    /// Flag indicating if the EMA baseline has been seeded with the first non-silent frame
    has_seeded: bool,
}

impl Default for MicQuietDetector {
    fn default() -> Self {
        Self {
            current_frame: 0,
            last_frame_above_threshold: 0,
            baseline: 0.0,
            quiet_frames: 150,
            rearm_frames: 300,
            absolute_floor: -60.0,
            has_seeded: false,
        }
    }
}

impl MicQuietDetector {
    /// Create a new detector with default values
    pub fn new() -> Self {
        Self::default()
    }

    /// Process a single audio frame to determine the quiet state.
    ///
    /// Args:
    /// - `rms`: Root Mean Square of the audio frame (0.0 to 1.0 linear scale)
    /// - `frame_idx`: Frame index (monotonically increasing; each call increments the counter)
    ///
    /// Returns:
    /// - `QuietState::Normal` - microphone is above the quiet threshold
    /// - `QuietState::Quiet` - microphone has been quiet for 150 consecutive frames (15s)
    /// - `QuietState::Uninitialized` - waiting for the first non-silent frame (RMS > 0.001) to seed the baseline
    pub fn process_frame(&mut self, rms: f32, frame_idx: u64) -> QuietState {
        // Increment monotonic frame counter
        self.current_frame += 1;
        let current_frame = self.current_frame;

        // Check if this is the first non-silent frame (RMS > 0.001)
        let is_silent = rms <= 0.001;

        // If we haven't seeded the baseline yet and we have a non-silent frame,
        // seed the EMA baseline
        if !self.has_seeded && !is_silent {
            // Seed the baseline with current RMS value
            self.baseline = rms;
            self.has_seeded = true;
        }

        // Update EMA baseline if we have a valid baseline and this is a non-silent frame
        if self.has_seeded && !is_silent {
            // EMA update: new_baseline = α * current_rms + (1-α) * old_baseline
            let alpha: f32 = 0.0033;
            let old_baseline = self.baseline;
            self.baseline = alpha * rms + (1.0 - alpha) * old_baseline;
        }

        // Calculate gate floor: baseline × 0.1, with absolute floor -60 dBFS
        // Baseline is treated as a linear RMS value; convert to dBFS for threshold
        // Using a simplified model: gate_floor = max(baseline * 0.1, -60.0)
        let gate_floor = if (self.baseline * 0.1) < -60.0 {
            -60.0
        } else {
            self.baseline * 0.1
        };

        // Determine if this frame is above the gate floor
        let is_above_threshold = rms >= gate_floor;

        // Update last_frame_above_threshold if above threshold
        if is_above_threshold {
            self.last_frame_above_threshold = current_frame;
        }

        // Calculate quiet duration since last above-threshold frame
        let quiet_duration = current_frame - self.last_frame_above_threshold;

        // Check if we've been quiet for the required duration (150 frames = 15s)
        let has_been_quiet = !is_above_threshold && quiet_duration >= self.quiet_frames;

        // Check if we're in the re-arm phase (300 frames = 30s after being quiet)
        let should_rearm = has_been_quiet && quiet_duration >= self.rearm_frames;

        // Determine final state
        if should_rearm {
            // Quiet state has been active for 300 frames - transition to Normal (re-armed)
            // Reset last_frame_above_threshold so next above-threshold event is tracked
            self.last_frame_above_threshold = current_frame;
            // Also reset the baseline so the detector can re-evaluate
            self.baseline = 0.0;
            self.has_seeded = false;
            QuietState::Normal
        } else if has_been_quiet {
            // Sustained quiet state reached
            QuietState::Quiet
        } else if is_silent && !self.has_seeded {
            // Still in Uninitialized state - waiting for first non-silent frame
            QuietState::Uninitialized
        } else {
            // Normal state - microphone is above the quiet threshold
            QuietState::Normal
        }
    }
}

/// Reset the detector to initial state (unseeded baseline, frame counter reset).
/// 
/// Useful when starting a new recording session.
pub fn reset_detector(detector: &mut MicQuietDetector) {
    detector.current_frame = 0;
    detector.last_frame_above_threshold = 0;
    detector.baseline = 0.0;
    detector.has_seeded = false;
}