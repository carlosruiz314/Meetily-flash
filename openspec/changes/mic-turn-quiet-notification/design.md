## Context

This change replaces the never-rolled-out `mic-quiet-notification` feature (which was scoped in on a consecutive-frames detector + in-app chip) with a turn-aware design better matched to real speech rhythms.

## Goals / Non-Goals

**Goals:**
- Detect when the user's microphone is too quiet during a turn — averaged over 15 seconds of actual speech-time, not wall-clock time
- Deliver the result as a native OS toast only; no in-app chip, no banner that persists beyond the session
- Respect existing consent/permission gates unchanged
- Use constants fixed by Whisper QC testing, not user-configurable

**Non-Goals:**
- In-app visual feedback of any kind
- User-configurable threshold or quiet window
- Full audio diagnostics beyond basic level monitoring
- Anything beyond a single OS toast once per meeting

## Decisions

### 1. Sliding window over speech frames (not consecutive frames)
**Why:** The old detector used 150 consecutive frames (15 s wall-clock) of *any* frames below the gate, which meant a single natural word-pause (200–500 ms) reset the entire counter, preventing the quiet streak from ever reaching 15 s even with low mic gain. User testing confirmed that normal conversation has multiple inter-word pauses per 10 s, making consecutive-frame logic impractical.

**Decision:** The new detector uses a **sliding window over speech frames only**. Silence frames are excluded from the window entirely — they never accumulate toward the 15 s. The window holds the last 1500 speech frames (15 s / 100 ms). Old frames are evicted as new ones arrive. This means pauses are free — only actual speech activity counts toward the 15 s speech-time average.

### 2. Measurement point: post-RNNoise, pre-normalizer
**Why:** In the old design, RMS was measured pre-mix (mic-only capture), which was correct for microphone-only monitoring but missed system-audio effects. Moving the measurement post-RNNoise suppresses steady background noise (fan, HVAC) from counting as turn time and artificially lowering the average, exactly matching the requirement "below the level at which transcription quality measurably degrades."

**Decision:** The RMS frame is fed from `audio/pipeline.rs` after the RNNoise noise suppression step (step 2) and before the EBU R128 loudness normalizer (step 3). This makes the turn flag dependent on the post-RNNoise signal, which correlates with what Whisper actually sees after noise suppression.

### 3. Fixed absolute RMS threshold (−30 dBFS / 0.0316)
**Why:** The user directive states: "threshold derived from Whisper QC testing, not user-configurable." A Whisper attenuation sweep (`tests/whisper_qc.rs`) found that quality degrades measurably (empty or near-empty transcript) below ~−30 dBFS. This is corroborated by published references that ASR quality falls off below roughly −30 dBFS. The constant is named `QUIET_RMS_F32` (0.0316 linear) and `QUIET_RMS_DBFS` (−30.0) for telemetry — satisfying "no magic numbers" because it has a documented derivation.

**Decision:** The quiet condition triggers when the sliding-window average RMS falls below `QUIET_RMS_F32 = 0.0316` (−30 dBFS). This constant lives in `domain/mic_turn.rs` with a citation to the QC harness.

### 4. Once-per-meeting notification, suppressed until recording stops
**Why:** The old design emitted a toast every time the detector crossed from Normal→Quiet. User exploration rejected this as "naggy." The new design emits a single toast once per detected meeting, then suppresses further fires until the recording phase transitions to `Idle` (recording stopped) or `meeting-ended` fires (stop-prompt banner shown, but recording may continue — stop-prompt only shows under 4 conditions; manual starts and "Keep Recording" never get it).

**Decision:** A session-scoped `notified_once` flag, cleared when `phase === 'Idle'` (recording stopped) OR `meeting-ended` fires. The OS toast is delivered on the first crossing from Active→Quiet with a full window. After that, `notified_once = true` prevents re-firing. The flag resets on `Idle` + `meeting-ended`.

### 5. Native OS toast only — no in-app chip
**Why:** An in-app chip was the central UI surface of the old design, but user exploration found no good place for it in the recording flow, and it was invisible when the app was backgrounded. The user explicitly said "I wouldn't show anything on the UI and actually use native OS notifications for this."

**Decision:** No `RecordingStatusBar` chip, no `data-testid="mic-quiet-chip"`, no amber pill. The change's tasks.md records: "no smoke spec — OS-native surface, outside the WebView mock's reach; per AGENTS.md §3 escape hatch, tasks record why no smoke spec."

### 6. Events renamed and payload preserved
**Decision:** `mic-level-low` → `mic-turn-quiet`; `mic-level-recovered` → `mic-turn-recovered`. Payload unchanged: `{ device_name, rms_level, threshold_db, timestamp }`.

## Migration Plan

This change is a net-new feature replacing the never-merged `mic-quiet-notification`:
1. New files added: `domain/mic_turn.rs`, `ports/mic_turn_detector.rs`, `use_cases/mic_turn_quiet.rs` (create from patterns of the old `mic_quiet_detection.rs`)
2. Modify existing: `audio/pipeline.rs` add `is_speaking: bool` to `MicLevelFrame`, move `feed_mic_level_monitor` call to after RNNoise step, update device_type check
3. Delete files: `domain/mic_quiet.rs`, `ports/mic_quiet_detector.rs`, `use_cases/mic_quiet_detection.rs`, `frontend/src-tauri/src/domain/mod.rs` old export, `frontend/src-tauri/src/ports/mod.rs` old export
4. Update: `notifications/types.rs` variant rename; `manager.rs` rename gate logic; `use_cases/notification_action.rs` unchanged (still accepts `meetily://sound-settings`)
5. Frontend `RecordingStatusBar.tsx`: delete all `mic-level-low`/`mic-level-recovered` listeners and the amber chip; delete `mic-quiet-notification.spec.ts` (no OS-to-WebView smoke possible)
6. Delete `openspec/changes/mic-quiet-notification/` (old change dir)
7. Branch renamed `enhance/mic-turn-quiet-notification`; `main` only receives the net-new feature

## Open Questions

- None. All seven design decisions are locked in by the user directives and the Thread C decisions from the conversation history.

## Risks / Trade-offs

[1] **False negatives below −30 dBFS** — if a user's mic is at −31 dBFS, the detector won't fire.  
**Trade-off:** The −30 dBFS threshold is intentionally conservative — it's the point where Whisper quality starts to degrade. A mic that quiet likely needs attention anyway.

[2] **Steady noise below threshold** — a constant fan noise at −35 dBFS would be excluded from the average (silence frames dropped), so the detector won't fire. This is the intended behavior: the feature is about the user's voice being too quiet, not ambient noise.

[3] **First-meeting latency** — the window needs 1500 speech frames (15 s) before the average is well-defined. The first notification cannot fire before that. For a 10 s meeting, no notification fires — which is correct per spec.
