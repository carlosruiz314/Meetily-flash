// Fixture-backed audio stream for the E2E audio test pipeline.
//
// WHY: Production Windows recording captures the real default output device
// (WASAPI loopback). To make the harness deterministic and offline without OS
// playback timing, we feed pre-decoded fixture PCM through the exact same
// AudioCapture → ring-buffer path that hardware uses — no mocks.
//
// Device convention: device.name starts with "loopback://" followed by the path
// to a fixture file, e.g. "loopback://fixture_clips/clip-01-172s.wav".
//
// The harness threads fixture paths through start_streams() by wrapping them in
// AudioDevice objects whose name carries this prefix, so existing
// RecordingManager::start_recording calls work unchanged.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use log::info;
use tokio::sync::mpsc;

use super::pipeline::AudioCapture;
use super::decoder::decode_audio_file;
use super::devices::AudioDevice;
use super::pipeline::MicLevelFrame;
use super::recording_state::{AudioChunk, DeviceType, RecordingState};
use super::stream::{AudioStream, StreamBackend};

// Chunk size ~ 50 ms at decoded sample rate (matches pipeline processing granularity).
const CHUNK_MS: u64 = 50;

fn chunk_samples_from_rate(sample_rate: u32, channels: u16) -> usize {
    // samples per channel per chunk = SAMPLE_RATE * CHUNK_MS / 1000
    let per_chan = (sample_rate as f64 * CHUNK_MS as f64 / 1000.0) as usize;
    per_chan * channels as usize
}

/// Detect a fixture-backed device by its name prefix.
pub fn is_fixture_device(device: &AudioDevice) -> bool {
    device.name.starts_with("loopback://")
}

const FIXTURE_ROOT: &str = "fixture_clips";

/// Extract the fixture file path from a fixture device name.
pub fn fixture_path_from_device(device: &AudioDevice) -> Option<PathBuf> {
    let rest = match device.name.strip_prefix("loopback://") {
        Some(s) => s,
        None => return None,
    };
    // Resolve relative to the fixture_clips directory; reject traversal attempts.
    if !rest.starts_with(&format!("{}/", FIXTURE_ROOT)) {
        return None;
    }
    Some(PathBuf::from(rest))
}

/// Create an audio stream backed by a fixture file instead of hardware.
///
/// Reads the fixture PCM in ~50 ms chunks at the decoded sample rate, sleeps
/// until the chunk's real duration elapses, and feeds each chunk into
/// AudioCapture::process_audio_data exactly as a hardware stream would. This
/// exercises the real capture→mixing→recording pipeline end-to-end.
///
/// Mirrors stream.rs create_cpal_stream: a fresh AudioCapture per stream, so
/// stale normalizer state never carries between runs.
pub async fn create_fixture_backed(
    device: Arc<AudioDevice>,
    state: Arc<RecordingState>,
    device_type: DeviceType,
    recording_sender: Option<mpsc::UnboundedSender<AudioChunk>>,
    gate_floor_dbfs: i32,
    mic_level_sender: Option<mpsc::UnboundedSender<MicLevelFrame>>,
    fixture_path: PathBuf,
) -> Result<AudioStream> {
    info!(
        "🎵 Creating fixture-backed stream for device: {} (fixture: {})",
        device.name,
        fixture_path.display()
    );

    let decoded = decode_audio_file(&fixture_path)?;

    let sample_rate = decoded.sample_rate;
    let channels = decoded.channels;
    let samples = decoded.samples; // interleaved Vec<f32>

    let chunk_len = chunk_samples_from_rate(sample_rate, channels).max(1);

    // Create AudioCapture first so the spawned task can reference it
    let capture = AudioCapture::new(
        device.clone(),
        state.clone(),
        sample_rate,
        channels,
        device_type,
        recording_sender,
        mic_level_sender,
        gate_floor_dbfs,
    );

    let task = tokio::spawn(async move {
        for offset in (0..samples.len()).step_by(chunk_len) {
            let end = (offset + chunk_len).min(samples.len());
            let chunk = &samples[offset..end];
            capture.process_audio_data(chunk);
            tokio::time::sleep(tokio::time::Duration::from_millis(CHUNK_MS)).await;
        }
        info!("🎵 Fixture playback finished ({} samples fed)", samples.len());
    });

    let stream = AudioStream::from_backend(
        device.clone(),
        StreamBackend::FixtureBacked {
            task: Some(task),
            fixture_path,
        },
    );

    Ok(stream)
}

/// Dispatch: fixture device → fixture-backed stream; otherwise the real
/// AudioStream::create path. Called from AudioStreamManager::start_streams.
pub async fn maybe_create_stream_for_device(
    device: Arc<AudioDevice>,
    state: Arc<RecordingState>,
    device_type: DeviceType,
    recording_sender: Option<mpsc::UnboundedSender<AudioChunk>>,
    gate_floor_dbfs: i32,
    mic_level_sender: Option<mpsc::UnboundedSender<MicLevelFrame>>,
    fixture_path: Option<PathBuf>,
) -> Result<AudioStream> {
    if is_fixture_device(&device) {
        let path = fixture_path
            .or_else(|| fixture_path_from_device(&device))
            .ok_or_else(|| anyhow::anyhow!("fixture device {} has no fixture path", device.name))?;
        create_fixture_backed(
            device,
            state,
            device_type,
            recording_sender,
            gate_floor_dbfs,
            mic_level_sender,
            path,
        )
        .await
    } else {
        AudioStream::create(
            device,
            state,
            device_type,
            recording_sender,
            gate_floor_dbfs,
            mic_level_sender,
        )
        .await
    }
}
