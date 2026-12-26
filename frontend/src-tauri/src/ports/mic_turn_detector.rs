use crate::domain::TurnQuietState;

/// Port trait for the microphone turn-aware quiet detector.
///
/// Pure domain logic — the adapter (`audio/`) implements this trait and
/// feeds frames from the mic-only capture path to the detector.
pub trait MicTurnDetectorPort {
    /// Process one 100 ms frame of mic-level RMS data.
    ///
    /// Args:
    /// - `rms`: Root Mean Square of the audio frame (0.0 to 1.0 linear scale)
    /// - `frame_idx`: Frame index (monotonically increasing; each call increments the counter)
    ///
    /// Returns:
    /// - `TurnQuietState::Uninitialized` - waiting for first non-silent frame
    /// - `TurnQuietState::Active` - average RMS above QUIET_RMS_F32
    /// - `TurnQuietState::Quiet` - average RMS below QUIET_RMS_F32 (condition met)
    fn process_frame(&self, rms: f32, _frame_idx: u64) -> TurnQuietState;
}
