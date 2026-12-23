use crate::domain::QuietState;

/// Port trait for the microphone quiet detector state machine.
/// 
/// Pure domain logic — the adapter (`audio/`) implements this trait and
/// feeds frames from the mic-only capture path to the detector.
pub trait MicQuietDetectorPort {
    /// Process a single audio frame to determine the quiet state.
    /// 
    /// Args:
    /// - `rms`: Root Mean Square of the audio frame (0.0 to 1.0 linear scale)
    /// - `frame_idx`: Frame index (monotonically increasing; each call increments the counter)
    /// 
    /// Returns:
    /// - `QuietState::Normal` - microphone is above the quiet threshold
    /// - `QuietState::Quiet` - microphone has been quiet for 150 consecutive frames (15s)
    /// - `QuietState::Uninitialized` - waiting for first non-silent frame (RMS > 0.001) to seed baseline
    fn process_frame(&self, rms: f32, frame_idx: u64) -> QuietState;
}
