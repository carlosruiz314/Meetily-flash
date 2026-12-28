## Context

The repo has no end-to-end path that feeds stored audio into the production recording pipeline (mic + system capture → AudioMixerRingBuffer → VAD filter → Whisper transcription → transcript-update events → UI render). Unit tests exercise individual components (cpal device stubs, ring-buffer math, VAD filter logic, Whisper mock) but nothing exercises the full integration from fixture audio through the real cpal stream to transcript render. This change adds that seam.

## Goals / Non-Goals

**Goals:**
- Emulate a real meeting by injecting synthetic/fixture audio through the live capture→mix→VAD→Whisper→UI render path on Windows
- Evaluate pass/fail on two lanes: transcript accuracy (WER vs manifest) and live-render UI assertions (transcript rows appear during playback, speaker badges render, badge phases are correct)
- Include mandatory adversarial TDD gates (silence-only, sample-rate mismatch, device disconnected mid-recording, prompt injection) making them testable end-to-end
- Stay cross-component: reuse existing `RecordingManager`, `AudioStream`, `AudioMixerRingBuffer`, `VAD` filter, `WhisperEngine` — no new adapters beyond extending the Windows loopback path
- Provide deterministic fixture corpus under `fixture_clips/` with a manifest (`clips_manifest.md`) linking each clip to expected SYNTH rows and EAR verdicts
- Add one Playwright smoke spec `frontend/e2e/smoke/e2e-audio-test-pipeline.spec.ts` per AGENTS.md §137

**Non-Goals:**
- Supporting macOS or Linux (Windows-only for now; fallback to code-level file-backed device if WASAPI proves impractical)
- Testing device-disconnect / permission-denied scenarios that require OS-level permission dialogs (these are scoped out of MVP)
- Adding Zod frontend schemas (follow-up `frontend-zod-schemas` change)
- Building a CI matrix or hosted test runner — this runs locally on developer machines only

## Decisions

- **Input modality**: Windows WASAPI loopback device on the default output device triggers loopback automatically via `cpal::OutputStream::build_input_stream`. No BlackHole install needed. Falls back to Option A (code-level file-backed device) if cpal loopback unavailable.
- **Sample rate**: Pipeline asserts 48 kHz; fixture clips will be resampled to 48 kHz via rubato SincResampler already imported in `pipeline.rs`/`import.rs`. If the clip is already 48 kHz, resampling is a no-op.
- **Eval architecture**: Dual lanes — (1) WER accuracy lane against per-clip manifest, (2) live-render lane via Playwright smoke spec. Both share the same injected audio source; assertions are independent.
- **Adversarial gates**: All four mandatory AGENTS.md §4 categories for audio/transcription pipeline (empty buffer, silence-only, oversized, device disconnected) plus prompt-injection and sample-rate mismatch will have red tests written before implementation. The harness makes these testable end-to-end.
- **Playwright mock dispatcher**: Follow the existing module-seam pattern (`@tauri-apps/api/core` interception) so smoke spec invokes `invoke('start_recording', {...})` without reaching Rust; the mock returns canned fixture responses.
- **Branch**: `enhance/e2e-audio-test-pipeline` per AGENTS.md §7.

## Risks / Trade-offs

- [Risk] WASAPI loopback on Windows may not be available in all environments (e.g., restricted VMs, certain audio stacks). 
  - Mitigation: Provide fallback to Option A (code-level file-backed device) that does not require loopback; the harness still runs but uses a different injection path.
- [Risk] Fixture audio resampling quality may differ from native 48 kHz recordings, potentially affecting Whisper accuracy assertions. 
  - Mitigation: Limit fixture clips to those natively at 48 kHz; verify resampling does not introduce audible artifacts by listening to a sample or running a quick A/B with a known clip.
- [Risk] Prompt injection through synthetic speech is harder to control than text injection. 
  - Mitigation: The adversarial gate tests prompt injection in the transcript text received from Whisper, not in the input audio; the input is fixture clips with known content, and the gate is on the Whisper output path, which is already validated against a schema.
- [Risk] Dual eval lanes (WER + live-render) may surface inconsistencies between transcript accuracy and UI render timing. 
  - Mitigation: The live-render lane asserts rows appear during playback, not after; timing windows are calibrated to the 600 ms mixing window. If discrepancies appear, the WER lane provides orthogonal validation.
