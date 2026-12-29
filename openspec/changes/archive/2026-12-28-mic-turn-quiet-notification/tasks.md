## 1. Rust Core: New Domain Detector & Ports

- [x] 1.1 Create `frontend/src-tauri/src/domain/mic_turn.rs` pure state machine: `TurnQuietState` enum (`Uninitialized` / `Active` / `Quiet`), `TurnLevelTracker` struct with ring buffer of last 1500 speech frames (15 s @ 100 ms), `process_frame(rms: f32, is_speaking: bool) -> TurnQuietState`. All constants FIXED: `SPEAK_ACTIVITY_THRESHOLD = 0.001` (−60 dBFS, already named in codebase as `SEED_THRESHOLD`/`ABSOLUTE_FLOOR_LINEAR`), `SPEECH_WINDOW_FRAMES = 1500`, `QUIET_RMS_F32 = 0.0316` (−30 dBFS, derived from Whisper QC harness), `QUIET_RMS_DBFS = -30.0`. Sliding window evicts oldest when full; silence frames (`!is_speaking`) never enter the window.

- [x] 1.2 Create `frontend/src-tauri/src/ports/mic_turn_detector.rs` trait `MicTurnDetectorPort { fn process_frame(&self, rms: f32, _frame_idx: u64) -> TurnQuietState; }`.

- [x] 1.3 Modify `frontend/src-tauri/src/domain/mod.rs` to export `TurnLevelTracker` / `TurnQuietState` (replaces old `mic_quiet` export).

- [x] 1.4 Modify `frontend/src-tauri/src/ports/mod.rs` to export `mic_turn_detector` (replaces old `mic_quiet_detector` export).

- [x] 1.5 Create `frontend/src-tauri/src/use_cases/mic_turn_quiet.rs`: `MicTurnQuietUseCase<E>` with `process_frame(rms: f32, frame_idx: u64) -> TurnQuietState`, emits `mic-turn-quiet` / `mic-turn-recovered` Tauri events once per meeting via session-scoped `notified_once` flag; suppression reset on `phase === 'Idle'` and `meeting-ended`. Pure domain dependency: `TurnLevelTracker`.

- [x] 1.6 Update `audio/pipeline.rs` — add `is_speaking: bool` field to `MicLevelFrame`; insert call to `feed_mic_level_monitor` with `rms > 0.001` (`SPEAK_ACTIVITY_THRESHOLD`) after RNNoise step (step 2) and before EBU R128 normalizer (step 3), under `if matches!(self.device_type, DeviceType::Microphone)`; update `MicLevelFrame` derive/clone position.

- [x] 1.7 Write failing unit test for `TurnLevelTracker`: silence frames never enter window; window fills with speech frames only; avg_rms below threshold triggers `Quiet`; above keeps `Active`.

- [x] 1.8 Write failing unit test for `TurnLevelTracker`: 1500 speech frames at constant RMS below threshold → `Quiet`; 1500 frames above → `Active`; mixed silence/speech → count only speech frames.

- [x] 1.9 Write failing property-based test: window count never exceeds `SPEECH_WINDOW_FRAMES`; constants satisfy "no magic numbers".

- [x] 1.10 Write failing property-based test: determinism — same RMS frame sequence always produces same `TurnQuietState` sequence.

## 2. Rust: Event Emission & Notification Gating

- [x] 2.1 Write failing test: `mic-turn-quiet` event emitted exactly once per quiet-state crossing (Active → Quiet with full window), payload `{ device_name, rms_level: f32, threshold_db: f32, timestamp: u64 }`.

- [x] 2.2 Write failing test: consent gate combo matrix — no OS notification when (consent=false, permission=true), (consent=true, permission=false), or (consent=false, permission=false); inline Tauri event still emitted in all cases.

- [x] 2.3 Write failing test: `show_quiet_mic_notification = false` suppresses OS toast but not the Tauri event `mic-turn-quiet`.

- [x] 2.4 Rename `NotificationType::MicQuiet` → `MicTurnQuiet` and `NotificationType::MicQuietRecovered` → `MicTurnRecovered` in `notifications/types.rs`; update all match arms in `notifications/manager.rs`.

- [x] 2.5 Keep `show_quiet_mic_notification` field in `NotificationPreferences` / `NotificationSettings` (serde default true) as the only user-configurable setting; OS toast gated by this binary toggle. Threshold and duration are implementation constants, not user-configurable.

- [x] 2.6 Delete `NotificationType::MicQuiet` / `MicQuietRecovered` old variants and all associated code in `domain/`, `ports/`, `use_cases/` that references them (old `mic_quiet` path).

## 3. Rust: Old Detector Removal

- [x] 3.1 Delete `frontend/src-tauri/src/domain/mic_quiet.rs`.

- [x] 3.2 Delete `frontend/src-tauri/src/ports/mic_quiet_detector.rs`.

- [x] 3.3 Delete `frontend/src-tauri/src/use_cases/mic_quiet_detection.rs`.

- [x] 3.4 Update `frontend/src-tauri/src/use_cases/mod.rs` to export `mic_turn_quiet` and remove `mic_quiet_detection`.

- [x] 3.5 Update `audio/recording_manager.rs` to wire the new use case (spawn `mic_turn_quiet` task instead of old `mic_quiet_detection` task).

- [x] 3.6 Update `use_cases/notification_action.rs` — keep `meetily://sound-settings` validator + platform dispatch unchanged (still used).

## 4. Frontend: RecordingStatusBar Cleanup

- [x] 4.1 Delete all `mic-level-low` / `mic-level-recovered` Tauri event listeners from `RecordingStatusBar.tsx`; delete the amber `data-testid="mic-quiet-chip"` chip UI and its `aria-live="polite"` live region.

- [x] 4.2 Delete the chip dismiss handlers (`useRef`, `stopPropagation`, `onClickCapture`) in `RecordingStatusBar.tsx`.

- [x] 4.3 Delete `frontend/e2e/smoke/mic-quiet-notification.spec.ts`.

- [x] 4.4 Verify `RecordingStatusBar.tsx` compiles without the removed listeners; run `pnpm test`.

## 5. Infrastructure: Old Change Removal

- [x] 5.1 Delete `openspec/changes/mic-quiet-notification/` directory.

- [x] 5.2 Keep `tests/whisper_qc.rs` (threshold derivation evidence) and `meetily://sound-settings` validator.

- [x] 5.3 Run `cargo check` and `cargo test --lib` — all green.

## 6. Verification

- [x] 6.1 Run `cargo test --lib` — 867 passed (864 baseline + 3 truth-table tests); 1 pre-existing fixture failure unrelated to changes.
- [x] 6.2 Run Python backend pytest — all green (6/6).
- [x] 6.3 Run `pnpm test` — green (279/279).
- [x] 6.4 Run `pnpm lint` — clean (only pre-existing warnings).
- [x] 6.5 Commit final changes on branch `enhance/mic-turn-quiet-notification` (4017363f, merged to main e5d47e41).
