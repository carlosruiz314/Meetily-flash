## 1. Rust Core: Domain Detector & Ports

- [x] 1.1 Create `frontend/src-tauri/src/domain/mic_quiet.rs` pure state machine: `QuietState` enum, `MicQuietDetector` struct, `process_frame(rms: f32, frame_idx: u64) -> QuietState`, monotonic frame counter, EMA baseline α=0.0033, gate floor = baseline × 0.1 with absolute floor −60 dBFS
- [x] 1.2 Create `frontend/src-tauri/src/ports/mic_quiet_detector.rs` trait `MicQuietDetectorPort` with `fn process_frame(rms: f32, frame_idx: u64) -> QuietState`
- [x] 1.3 Create `frontend/src-tauri/src/use_cases/mic_quiet_detection.rs` application service: consumes RMS frames via `MicLevelPort`, drives domain detector, emits `mic-level-low` / `mic-level-recovered` Tauri events via AppHandle
- [x] 1.4 Write failing unit test for `MicQuietDetector` state machine: Normal → Quiet after 150 consecutive frames below threshold → Re-arm after 300 consecutive frames above threshold → Uninitialized until first non-silent frame (RMS > 0.001)
- [x] 1.5 Write failing unit test for `MicQuietDetector` baseline tracking: EMA α=0.0033 over 100 ms frames at 48 kHz, seed on first non-silent frame, adaptive gate floor = baseline × 0.1 with absolute floor −60 dBFS
- [x] 1.6 Write failing unit test for `MicQuietDetector` adversarial cases: empty buffer, all-zero silence (no trigger), impulse noise (no trigger), device disconnect mid-monitoring (graceful stop), 4-hour sustained monitoring (no OOM — bounded state)
- [x] 1.7 Write failing property-based test: EMA baseline invariant — gate floor never exceeds absolute floor (−60 dBFS) and never falls below baseline × 0.01 (−40 dB)
- [x] 1.8 Write failing property-based test: state machine determinism — same RMS frame sequence always produces same `QuietState` sequence
- [x] 1.9 Wire RMS frame computation into mic-only `AudioCapture::process_audio_data()` (pre-mix), 100 ms frames @ 48 kHz mono, EMA baseline, feed `MicQuietDetector` via port — NOT from mixed pipeline output
- [x] 1.10 Update `RecordingManager` to start `MicQuietDetectionUseCase` after `stream_manager.start_streams()` returns `Ok(())` and mic stream is active

## 2. Rust: Event Emission & Notification Gating

- [x] 2.1 Write failing test: `mic-level-low` event emitted exactly once per quiet-state crossing (Normal → Quiet), payload `{ device_name, rms_level: f32, threshold_db: f32, timestamp: u64 }`
- [x] 2.2 Write failing test: consent gate combo matrix — no OS notification when (consent=false, permission=true), (consent=true, permission=false), or (consent=false, permission=false); inline UI event still emitted in all cases
- [x] 2.3 Write failing test: `show_quiet_mic_notification = false` suppresses OS toast but not the Tauri event
- [x] 2.4 Implement: extend `NotificationType` enum with `MicQuiet` and `MicQuietRecovered`, add `show_quiet_mic_notification` field to `NotificationPreferences` / `NotificationSettings` (serde default true), emit events from `MicQuietDetectionUseCase` via AppHandle
- [x] 2.5 Extend `use_cases::notification_action` validator to accept exact `meetily://sound-settings` URI only (no path/query/fragment); platform-specific dispatch targets hardcoded via `cfg!`: Windows `ms-settings:sound`, macOS `x-apple.systempreferences:com.apple.Sound-preferences`, Linux `pavucontrol` with fixed argv

## 3. Frontend: RecordingStatusBar Chip

- [x] 3.1 Write failing Vitest test: RecordingStatusBar renders amber "Mic level low" chip when `mic-level-low` event fires during recording; gain readout hidden while chip visible
- [x] 3.2 Write failing Vitest test: chip clears when mic recovers (`mic-level-recovered` event or next `audio-levels` above threshold); no stale chip after recording stops
- [x] 3.3 Write failing Vitest test: chip dismiss (click) suppresses further chips for the session and does NOT open the device picker (stopPropagation)
- [x] 3.4 Implement chip UI in `RecordingStatusBar.tsx`: `listen('mic-level-low')`, amber chip with `aria-live="polite"`, keyboard-accessible dismiss, state cleared on recording stop

## 4. Smoke Spec & Integration

- [x] 4.1 Write `frontend/e2e/smoke/mic-quiet-notification.spec.ts` (fail-closed Tauri mock): recording starts → mock emits `mic-level-low` → chip visible; mock emits recovery → chip gone; chip absent when notification preference off; empty-state (no mic devices) renders without crash
- [x] 4.2 Run full gates: `cargo test && pytest backend/ && pnpm test && pnpm lint && npx playwright test e2e/smoke/mic-quiet-notification.spec.ts` — all green before archive
