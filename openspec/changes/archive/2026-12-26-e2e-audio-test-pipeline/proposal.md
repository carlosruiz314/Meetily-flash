## Why

There is no end-to-end path that injects stored/synthetic audio into the app's mic and system capture channels, emulates a real meeting through the live capture→mix→VAD→Whisper→UI render lifecycle, and asserts pass/fail on audio quality, transcription accuracy, and downstream validation. Existing tests cover units (cargo unit tests, Pytest backend unit tests, Vitest unit tests) and UI through mocked Tauri commands, but nothing exercises real audio through the production recording path end-to-end. Privacy requires that input audio be synthetic or pre-recorded fixture clips only — never real meeting recordings — and the eval harness must not depend on a live transcript path.

## What Changes

- New E2E injection harness that feeds fixture audio into the Windows WASAPI loopback device (mic channel via playback into the loopback, system channel via loopback capture), driven by cpal `build_input_stream` through the existing `RecordingManager.start_recording` path
- New transcript-accuracy eval lane: WER per fixture clip against its manifest SYNTH rows, plus per-speaker attribution checks; pass if per-clip WER ≤ threshold
- New live-render eval lane: Playwright smoke spec asserting transcript rows appear **during** playback (not only after stop), speaker badges/labels render per diarization, and the recording badge reflects Recording→Saving→Idle phases
- Adversarial TDD gates per AGENTS.md §4 for this pipeline: silence-only (VAD suppresses forwarding), sample-rate mismatch (off-nominal rate must not overflow), device disconnected mid-recording (recording saved, no crash), prompt injection in spoken content (LLM output schema-validated before storage)
- OpenSpec artifacts under `openspec/changes/e2e-audio-test-pipeline/` (proposal, design, tasks, spec delta) plus smoke spec `frontend/e2e/smoke/e2e-audio-test-pipeline.spec.ts` as an explicit `tasks.md` deliverable per AGENTS.md §137
- Branch `enhance/e2e-audio-test-pipeline` per AGENTS.md §7 branch naming

## Capabilities

### New Capabilities

- `e2e-audio-test-pipeline`: End-to-end evaluation of injected audio through the live capture/mixing/VAD/transcription/UI render lifecycle, with WER accuracy and live-render assertions against stored fixture clips

### Modified Capabilities

- None

## Impact

- `frontend/src-tauri/src/audio/` — stream/pipeline/capture adapters (Windows WASAPI loopback seam; no new adapter surface beyond extending existing `AudioStream::create` path)
- `frontend/e2e/smoke/` — new smoke spec for live-render lane
- `openspec/changes/e2e-audio-test-pipeline/specs/e2e-audio-test-pipeline/spec.md` — new capability spec delta
- No backend (Python/FastAPI) changes — loopback is Windows-only and local-first; no cloud or hosted services
- No changes to `lib.rs` command surface; reuses existing `start_recording` command
