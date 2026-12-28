# e2e-audio-test-pipeline Specification

## Purpose
TBD - created by archiving change e2e-audio-test-pipeline. Update Purpose after archive.
## Requirements
### Requirement: Fixture audio injection through Windows WASAPI loopback

On Windows, the harness SHALL inject stored fixture audio into the microphone and system capture channels through the Windows WASAPI loopback device (cpal `build_input_stream` on the default output device), so the real `RecordingManager.start_recording` capture path runs: audio stream callbacks → `AudioMixerRingBuffer` (600 ms mixing window) → VAD filter → `WhisperEngine` → `transcript-update` events. No mock may substitute for the capture, mixing, or transcription stages.

#### Scenario: Fixture clip plays through the real capture path
- **WHEN** the harness starts a recording with a fixture clip injected into the loopback device
- **THEN** the clip's samples reach `AudioMixerRingBuffer` as real mic/system chunks, not mocked vectors
- **AND** the recording lifecycle runs through `AudioStream::create`, not a stub

#### Scenario: Windows-only platform scope
- **WHEN** the harness runs on a non-Windows host
- **THEN** it reports "unsupported platform" and does not attempt WASAPI loopback

#### Scenario: Fallback injection seam
- **WHEN** WASAPI loopback is unavailable on the host
- **THEN** the harness falls back to the code-level file-backed device (Option A) or fails with a clear message naming the unavailable loopback

---

### Requirement: Transcript accuracy eval lane (WER)

The harness SHALL compute Word Error Rate (WER) per fixture clip against the clip's expected SYNTH transcript rows from `clips_manifest.md`, and it SHALL assert per-speaker attribution (the expected speaker label must not render as a different speaker).

#### Scenario: Pass verdict on accurate transcription
- **WHEN** a clip's WER is at or below the configured threshold
- **THEN** the clip receives a PASS verdict

#### Scenario: Fail verdict on inaccurate transcription
- **WHEN** a clip's WER exceeds the configured threshold
- **THEN** the clip receives a FAIL verdict and the eval reports the mismatched words

#### Scenario: Per-speaker attribution asserted
- **WHEN** a clip's rendered transcript attributes a SYNTH row to an unexpected speaker
- **THEN** the eval fails, naming the speaker mismatch

---

### Requirement: Live-render eval lane (Playwright smoke spec)

The harness SHALL include a Playwright smoke spec at `frontend/e2e/smoke/e2e-audio-test-pipeline.spec.ts` that drives the real recording start→stop flow with the fail-closed Tauri mock and asserts that transcript rows appear during playback (not only after stop), speaker badges/labels render per diarization, and the recording badge reflects the correct Recording→Saving→Idle phases.

#### Scenario: Transcript rows render per manifest fixture
- **WHEN** the meeting-details page loads with fixture transcripts seeded from clip SYNTH rows
- **THEN** each transcript row text becomes visible in the UI
- **AND** speaker badges render with expected labels per manifest

#### Scenario: Speaker badge and label render
- **WHEN** a transcript row with a speaker label renders
- **THEN** the speaker badge shows the expected label from the manifest

#### Scenario: Recording badge phases
- **WHEN** the recording lifecycle transitions
- **THEN** the badge shows Recording, then Saving, then Idle in order

---

### Requirement: Adversarial gates for audio pipeline (AGENTS.md §4)

The harness SHALL include red/green gates for mandatory AGENTS.md §4 adversarial categories, each written as a failing test before its fix.

#### Scenario: Silence-only audio is not forwarded to Whisper
- **WHEN** an all-zero-sample fixture is injected
- **THEN** VAD forwards zero chunks to Whisper and no transcript is produced

#### Scenario: Sample-rate mismatch does not overflow the buffer
- **WHEN** a 44.1 kHz fixture is injected when the pipeline expects 48 kHz
- **THEN** resampling occurs and the buffer does not overflow (no `SYSTEM AUDIO BUFFER OVERFLOW`)

#### Scenario: Device disconnected mid-recording saves the recording
- **WHEN** the injected audio source stops mid-recording (device-disconnect simulation)
- **THEN** `DeviceDisconnectedError` is surfaced and the in-progress recording is saved without a crash

#### Scenario: Prompt injection in transcript text is schema-validated
- **WHEN** spoken/transcript content contains adversarial LLM instructions
- **THEN** any LLM output is validated against the schema before touching storage and the injected instruction cannot alter stored data

#### Scenario: Empty buffer and oversized input are handled
- **WHEN** zero-byte chunks are delivered or an oversized (4-hour) fixture is injected
- **THEN** the pipeline does not OOM and does not forward empty chunks to Whisper

