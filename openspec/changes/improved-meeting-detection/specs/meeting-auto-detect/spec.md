## ADDED Requirements

### Requirement: Detect calls by active app and audio activity

The detector SHALL consider an active call detected when a known-call process holds an active capture session: a known call application whose executable matches `KNOWN_CALL_PROCESSES` by case-insensitive exact basename match, and which holds an `AudioSessionStateActive` WASAPI capture session, is a sufficient entry signal on its own. Process identity replaces vendor signaling; no signaling connection and no window-title match is required. Bare audio activity from any other process is not an entry signal.

This extends the canonical entry formula at `openspec/specs/meeting-auto-detect/spec.md:31` (`has_conn = has_turn_connection || (signaling_active && has_browser_capture_session)`). The `has_turn_connection` OR-term is removed (the TCP TURN scan was decommissioned 2026-08-26 because its CIDR ranges overlapped general Google Cloud hosting and produced persistent false-positive entries) and the `known_call_capture` OR-term is added, yielding `has_conn = (signaling_active && bc) || known_call_capture`, where `bc` is shorthand for `has_browser_capture_session()` (see the MODIFIED entry formula requirement below).

#### Scenario: Known call app active — sufficient entry without signaling (scenario S0)
- **WHEN** a known call application's executable (case-insensitive exact basename match against `KNOWN_CALL_PROCESSES`) holds an active WASAPI capture session
- **THEN** the detector SHALL transition to `InCall` and emit `meeting-detected`, without a signaling connection and without a window-title match, provided the connection is not pre-existing at detector start (D15).

#### Scenario: Audio activity signal only — excluded (scenario S1)
- **WHEN** an audio activity signal is present but no known call application holds a capture session
- **THEN** the detector SHALL NOT transition to `InCall`; audio activity alone is not entry.

### Requirement: Maintain call state per call without premature stops or blocked re-entry

Each call SHALL be tracked with its own call state (Live / SoundOnly / Over) derived from signal history with hysteresis, and the former adaptive 4 s / 15 s debounce split, the `exit_stable_latch` immutability rule, and the `stable_capture` machinery are removed and replaced by a single 15 s per-call exit debounce.

A call in a continued state SHALL NOT end while the call is still active, even if one signal drops transiently. The audio/capture signal that established entry is the exit signal: its drop starts the single per-call exit debounce; recovery before expiry returns the call to Live; expiry without recovery moves the call to Over and fires `meeting-ended`. A new call SHALL be detectable fresh after a previous call ended, without waiting for an observed full signal drop or a post-exit cooldown. Connections present at detector start are pre-existing and remain blocked (D15).

#### Scenario: S0 — transient single-signal drop during a live call
- **WHEN** a call is live and the exit signal drops while the other entry signal is still present
- **THEN** the call SHALL move to a continued (non-end) state (SoundOnly), the per-call exit debounce SHALL start, and no meeting-ended event SHALL be emitted at the drop; the call SHALL end only if the exit signal stays absent past the per-call exit debounce (scenario S2)

#### Scenario: S1 — exit signal drops and recovers before the per-call exit debounce expires
- **WHEN** the exit signal drops and then returns before the single per-call exit debounce expires
- **THEN** no meeting-ended event SHALL be emitted and the call SHALL continue

#### Scenario: S2 — exit signal drops past the per-call exit debounce
- **WHEN** the exit signal drops and the single per-call exit debounce expires without recovery
- **THEN** the call SHALL move to Over, the detector SHALL transition to Idle, and a meeting-ended event SHALL be emitted

#### Scenario: S3 — new call after a previous call ended
- **WHEN** a new connection appears after a previous call's meeting-ended
- **THEN** the new connection SHALL be detected and a meeting-detected event SHALL be emitted without waiting for an observed full signal drop or a post-exit cooldown

## MODIFIED Requirements

### Requirement: Entry formula — replace TURN OR-term with known-call OR-term

The entry formula SHALL be amended: the `has_turn_connection` OR-term is removed (see `openspec/specs/meeting-auto-detect/spec.md:31`, which states the formula, and `:16-17` for TURN-sufficiency prose context) because the TCP TURN scan was decommissioned 2026-08-26, and the `known_call_capture` OR-term is added, yielding `has_conn = (signaling_active && bc) || known_call_capture`, where `bc` is shorthand for `has_browser_capture_session()` and `known_call_capture` is the ADDED known-call capture signal. Calls are detected only through signaling+capture (Meet) or known-call capture (native vendors); there is no TURN-only entry path. There is no window-title match in entry.

#### Scenario: Entry via signaling and capture continues unchanged
- **WHEN** `signaling_active` is true and a browser process holds an active WASAPI capture session
- **THEN** the detector SHALL treat entry as satisfied provided `not_preexisting` holds (D15), per the canonical entry conjunction.

### Requirement: Detect when an active call ends

The system SHALL transition from `InCall` to `Idle` when the call's exit signal becomes false and remains false for the single per-call exit debounce (15 s). The exit signal is the capture signal that established entry: `has_browser_capture_session()` for calls entered via the signaling+bc conjunction, `known_call_capture` for calls entered via a known-call process holding an active capture session (see "Detect calls by active app and audio activity").

The former adaptive split SHALL be removed. `openspec/specs/meeting-auto-detect/spec.md:122-130` defines the exit rule as an adaptive 4 s / 15 s debounce split selected by the `stable_capture` latch (the `exit_stable_latch` immutability rule), with a separate 4 s TURN exit path driven by `has_turn_connection()`. The spec's load-bearing fields are `stable_capture`, `exit_stable_latch`, `bc_true_since`, and `STABLE_CONFIDENCE_WINDOW`; `stable_udp_debounce_duration` and `post_exit_suppress_reentry` do not appear in the canonical spec (implementation-only fields in `use_cases/meeting_detection.rs` and `detection/windows.rs`). This change removes the split, the latch, `stable_capture`, `bc_true_since`, `STABLE_CONFIDENCE_WINDOW`, `stable_udp_debounce_duration`, and `post_exit_suppress_reentry`, and replaces them with the single 15 s per-call exit debounce driven solely by the capture signal that established entry. The 4 s TURN exit path (`has_turn_connection()` as exit signal) is removed with the split (D2 asymmetric): capture-session state is the sole exit signal, so any call now exits via capture drop after the single 15 s debounce. There is no post-exit re-entry suppression: a fresh connection stamped after `detector_start` is immediately entry-eligible (D15 pre-existing gate retained).

`has_browser_capture_session()` checks whether any browser process (`chrome.exe`, `msedge.exe`, `firefox.exe`, `brave.exe`) holds an `AudioSessionStateActive` WASAPI capture session via `IAudioSessionManager2`; Chrome and Edge release the `getUserMedia` capture session within ~1–2 s of the user leaving the call (measured: ~1 s per archive 2026-05-19 spec line 8, ~2 s upper observation), and the session remains `Active` while the user is muted (`track.enabled=false`, not `track.stop()`). `has_meet_connection()` (broad Google TCP) remains `true` on the "You've left the meeting" lobby page and is not used for exit.

#### Scenario: UDP call exits on the single debounce
- **WHEN** the detector is in `InCall` for a UDP call AND the user clicks "Leave call" in Chrome or Edge
- **THEN** the browser's WASAPI capture session is released within ~1–2 s AND `has_browser_capture_session()` SHALL return `false` AND after it remains false for **15 s** the detector SHALL transition to `Idle` and emit `meeting-ended`

#### Scenario: WASAPI flicker during the debounce does not end the call
- **WHEN** the exit signal drops AND a subsequent poll reads true again before the 15 s debounce expires (flicker / release lag)
- **THEN** the debounce timer SHALL be cleared AND the call's per-call phase SHALL return to Live AND no `meeting-ended` SHALL fire

#### Scenario: Lobby page does not trigger exit
- **WHEN** the user is on the `meet.google.com` lobby page AND the browser still holds an active capture session
- **THEN** the debounce timer SHALL be cleared on every poll AND no exit SHALL fire

#### Scenario: Native known-call app exits on capture drop
- **WHEN** a call entered via `known_call_capture` AND the known-call process's capture session is released and stays absent for 15 s
- **THEN** the detector SHALL transition to `Idle` and emit `meeting-ended`

#### Scenario: Detector constructed mid-call exits conservatively
- **WHEN** the app starts while a meeting is already in progress AND the user leaves shortly after
- **THEN** the same single 15 s debounce SHALL apply (no stable-run classification exists to shorten it)

#### Scenario: WASAPI enumeration fails
- **WHEN** `has_browser_capture_session()` fails to initialise COM or enumerate sessions
- **THEN** it SHALL return `false` AND the 15 s debounce SHALL apply — the conservative default (may fire `meeting-ended` early rather than never)

### Requirement: Auto-start recording on call detection

The auto-start banner text SHALL be vendor-neutral: "Meeting detected — start recording?" (replacing "Google Meet call detected — recording in 10s" at `openspec/specs/meeting-auto-detect/spec.md:260`) since Thread B adds non-Meet vendors whose default title may be a timestamp fallback. The stop-prompt text SHALL be correspondingly vendor-neutral ("Meeting call ended — stop recording?" replacing "Call ended — stop recording in 10s [Stop now] [Keep recording]" at line 317).

#### Scenario: Neutral detect banner
- **WHEN** a `meeting-detected` event fires AND the auto-start prompt shows
- **THEN** the banner SHALL read "Meeting detected — start recording?" regardless of vendor

#### Scenario: Neutral stop-prompt banner
- **WHEN** a `meeting-ended` event fires AND the stop-prompt shows
- **THEN** the banner SHALL read "Meeting call ended — stop recording?" regardless of vendor

### Requirement: Debug-only detector simulation seam

The seam's full idle state SHALL NOT enumerate `stable_capture`; the field is removed from `DetectorObservation` and from the seam's idle output (canonical spec lines 386-390 enumerate the idle fields including `stable_capture = false` and `is_turn_exit = false`).

#### Scenario: Seam idle state matches DetectorObservation::default()
- **WHEN** the developer invokes `__dev_simulate_meeting("left", None)`
- **THEN** the fake observation SHALL equal `DetectorObservation::default()` with no `stable_capture` field

### Requirement: Cancel-suppression scope is per-call

The system SHALL NOT re-prompt for the same call after a user cancels an auto-start banner; the suppression flag resets when the state machine transitions back to `Idle`. The debounce window referenced by the scenarios below is the single 15 s per-call exit debounce (see "Detect when an active call ends"). Canonical requirement at `openspec/specs/meeting-auto-detect/spec.md:301-302`.

#### Scenario: User cancels, network blips briefly, connection returns
- **WHEN** the user has cancelled the current call's auto-start AND the connection signal drops for less than the single 15 s debounce window and reappears (no Idle transition occurred)
- **THEN** the detector SHALL NOT re-fire `meeting-detected` for this call

#### Scenario: User cancels, call truly ends, new call begins
- **WHEN** the user cancelled an earlier call AND the connection signal was absent for longer than the single 15 s debounce window (Idle transition occurred) AND a new connection appears
- **THEN** the detector SHALL fire `meeting-detected` for the new call; the cancel-suppression flag SHALL have been reset

## REMOVED Requirements

### Requirement: TURN-relay latch is scoped and non-blocking

Canonical requirement at `openspec/specs/meeting-auto-detect/spec.md:179-207`.

**Reason:** the latch existed solely to select the 4 s TURN exit debounce (`is_turn_exit = !has_turn_connection() && turn_established`); with the single 15 s capture-drop exit debounce the latch has no driver, and entry no longer has a TURN-only path (see MODIFIED entry formula). The `turn_established` latch, its gating rule, and its exit-selection role are removed. The entry-side TURN OR-term is removed with the scan itself (see MODIFIED entry formula); `known_call_capture` is retained as an entry OR-term in the formula above.
