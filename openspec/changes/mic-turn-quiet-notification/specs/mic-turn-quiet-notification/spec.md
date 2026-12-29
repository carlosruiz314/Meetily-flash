## ADDED Requirements

### Requirement: Turn-aware detection of a too-quiet microphone
The system SHALL monitor microphone RMS levels during recording and detect when the average RMS over a 15 s speech-time window falls below the absolute Whisper QC threshold (−30 dBFS / 0.0316 linear).

#### Scenario: Quiet mic detected during recording
- **GIVEN** a recording session has started with microphone input
- **WHEN** 1500 speech frames (15 s of actual speech-time, silence frames excluded) have been accumulated
- **AND** the average RMS of those speech frames is < 0.0316 (−30 dBFS)
- **THEN** the system SHALL emit `mic-turn-quiet` Tauri event exactly once per meeting

#### Scenario: Quiet mic not triggered during brief silence
- **GIVEN** a recording session has started
- **WHEN** the user pauses briefly between sentences (natural speech pauses)
- **AND** no 15 s window of sustained quiet speech occurs
- **THEN** no `mic-turn-quiet` event SHALL fire

### Requirement: Once-per-meeting notification suppression
The system SHALL suppress repeated `mic-turn-quiet` notifications within a single meeting. The suppression flag SHALL reset when the recording phase transitions to `Idle` (recording stopped) OR `meeting-ended` fires (recording does not auto-stop on meeting-ended; stop-prompt banner shown under 4 conditions only).

#### Scenario: Suppression after first quiet detection
- **GIVEN** a recording session with sustained quiet mic for >15 s
- **WHEN** `mic-turn-quiet` event fires
- **AND** the user continues recording in the same meeting
- **THEN** no additional `mic-turn-quiet` events SHALL fire until recording stops and restarts

#### Scenario: Suppression reset on meeting-ended
- **GIVEN** `meeting-ended` event has fired
- **WHEN** a new recording session starts
- **THEN** the suppression flag SHALL reset and `mic-turn-quiet` can fire again

### Requirement: Native OS toast only, no in-app chip
The system SHALL deliver the quiet-mic notification as a native OS toast only. No in-app amber chip or persistent UI surface SHALL be rendered.

#### Scenario: No chip rendered
- **GIVEN** `mic-turn-quiet` event has fired
- **WHEN** the notification is delivered
- **THEN** no `data-testid="mic-quiet-chip"` SHALL appear in the DOM, and no amber pill SHALL be rendered in `RecordingStatusBar.tsx`

### Requirement: Events renamed and payload preserved
The system SHALL emit `mic-turn-quiet` and `mic-turn-recovered` Tauri events (renamed from `mic-level-low` / `mic-level-recovered`) with payload `{ device_name, rms_level, threshold_db, timestamp }`.

#### Scenario: Event rename and payload
- **GIVEN** the `mic-turn-quiet` event fires
- **WHEN** the payload is inspected
- **THEN** it SHALL contain `{ device_name: string, rms_level: f32, threshold_db: f32, timestamp: u64 }` and NOT contain `mic-level-low`

### Requirement: Threshold derived from Whisper QC testing, not user-configurable
The system SHALL use the fixed threshold `QUIET_RMS_F32 = 0.0316` (−30 dBFS) for quiet detection, derived from Whisper QC harness attenuation sweep. This constant SHALL NOT be exposed as a user-configurable preference.

#### Scenario: Fixed threshold value
- **WHEN** the quiet detection logic evaluates the average RMS
- **THEN** the threshold SHALL be exactly 0.0316 linear (−30 dBFS) with no user-adjustable slider or field

### Requirement: 15 s sliding window over speech frames only
The system SHALL use a sliding window of exactly 1500 speech frames (15 s at 100 ms frames, 48 kHz mono, mic-only pre-mix path). Silence frames (RMS ≤ 0.001) SHALL never enter the window. The window SHALL evict oldest frames when full.

#### Scenario: Window fills with speech frames only
- **WHEN** RMS > 0.001 (speech activity) frames accumulate
- **THEN** the window counts only speech frames; silence frames are dropped and never contribute to the 1500-frame count

### Requirement: Consent gate same as existing notification system
The system SHALL gate the native OS toast by the existing consent preference: `consent_given && system_permission_granted && show_quiet_mic_notification`. The inline Tauri event `mic-turn-quiet` SHALL fire regardless of consent; the OS toast is the only consent-gated output.

#### Scenario: Consent gating
- **WHEN** consent_given=false or system_permission_granted=false or show_quiet_mic_notification=false
- **THEN** the `mic-turn-quiet` Tauri event SHALL fire, but the OS toast SHALL NOT appear
- **AND** the inline event SHALL have the same payload regardless of consent state
