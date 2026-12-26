## Why

Users whose microphone gain is too low get silently degraded transcription and never find out until the meeting is over. The never-rolled-out `mic-quiet-notification` change attempted to fix this with a consecutive-frames detector plus an in-app chip, but user exploration revealed two flaws: consecutive-frame counters reset on every natural speech pause (a 500 ms inter-word gap restarts the 15 s streak), and an in-app chip is invisible when the meeting window is not focused. This change replaces that design (before it ever ships) with a turn-aware detector measured in speech-time and delivered as a native OS notification — visible regardless of window focus, with no in-app UI surface at all.

## What Changes

- **BREAKING (within the unmerged branch only):** the `mic-quiet-notification` implementation is removed in full — `domain/mic_quiet.rs`, `ports/mic_quiet_detector.rs`, `use_cases/mic_quiet_detection.rs`, the RecordingStatusBar amber chip, the `mic-level-low` / `mic-level-recovered` Tauri events, the `NotificationType::MicQuiet`/`MicQuietRecovered` variants, and the `mic-quiet-notification.spec.ts` smoke spec. Since the old change was never merged to `main`, no released behavior is affected.
- New pure domain module `domain/mic_turn.rs`: sliding window over the last 1500 speech frames (15 s of speech-time at 100 ms frames), pauses excluded (`is_speaking = rms > 0.001`), quiet condition = window average RMS below `QUIET_RMS_F32` (−30 dBFS ≈ 0.0316), evaluated only when the window is full.
- New port `ports/mic_turn_detector.rs` (`MicTurnDetectorPort`) and use case `use_cases/mic_turn_quiet.rs` emitting `mic-turn-quiet` (and `mic-turn-recovered` for symmetry) once per detected meeting.
- Measurement point moves: mic RMS is sampled after RNNoise noise suppression (so steady noise never counts as turn time), before the EBU R128 normalizer (which would otherwise mask a quiet mic by boosting it to −23 LUFS).
- Notification is **native OS toast only** — no in-app chip. Gated by the existing consent gate (`consent_given && system_permission_granted && show_quiet_mic_notification`). Banner duration is OS-controlled; suppression resets on recording stop (`Idle`) and `meeting-ended` (recording does not auto-stop on meeting-ended; it only shows a stop-prompt under four conditions).
- Threshold `QUIET_RMS_F32` is a fixed named constant derived from a Whisper QC attenuation sweep (`tests/whisper_qc.rs`): transcription quality degrades measurably below ~−30 dBFS, corroborated by published references. Not user-configurable.
- Old change `openspec/changes/mic-quiet-notification` is deleted; this single change carries the full design (the old spec was never archived to `openspec/specs/`).

## Capabilities

### New Capabilities
- `mic-turn-quiet-notification`: Turn-aware detection of a too-quiet microphone — sliding 15 s speech-time window, absolute Whisper-QC-derived threshold, once-per-meeting native OS notification.

### Modified Capabilities
- `notifications`: The `NotificationType` enum gains `MicTurnQuiet` / `MicTurnRecovered` variants (replacing `MicQuiet` / `MicQuietRecovered`), and `NotificationPreferences` carries `show_quiet_mic_notification` (default `true`) gating the OS toast.

## Impact

- **Rust domain/ports/use_cases**: new `mic_turn` modules replace `mic_quiet` modules; `domain/mod.rs`, `ports/mod.rs`, `use_cases/mod.rs` updated.
- **Audio pipeline** (`audio/pipeline.rs`): `MicLevelFrame` gains `is_speaking: bool`; `feed_mic_level_monitor` moves after the RNNoise step (before the loudness normalizer); mic-only path unchanged otherwise.
- **Notifications** (`notifications/types.rs`, `manager.rs`): variant rename, same consent gate.
- **Frontend**: RecordingStatusBar chip code and `mic-level-low`/`mic-level-recovered` listeners removed; no new UI surface. No frontend smoke spec — the outcome is an OS-native toast outside the WebView mock's reach; tasks.md records this justification per AGENTS.md §3.
- **Deleted**: `domain/mic_quiet.rs`, `ports/mic_quiet_detector.rs`, `use_cases/mic_quiet_detection.rs`, `frontend/e2e/smoke/mic-quiet-notification.spec.ts`, `openspec/changes/mic-quiet-notification/`.
- **Kept**: `meetily://sound-settings` URI validator + platform dispatch from the old change (still used by notification action routing); Whisper QC harness `tests/whisper_qc.rs` (evidence for the threshold constant).
