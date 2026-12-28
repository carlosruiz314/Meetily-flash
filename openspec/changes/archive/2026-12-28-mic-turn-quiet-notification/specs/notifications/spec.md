## ADDED Requirements

### Requirement: Single OS toast per meeting for mic-turn-quiet-notification

The system SHALL emit a single system notification toast when the microphone state transitions from Active to Quiet with a full 1500-frame speech window, and SUPPRESS further notifications until the recording phase transitions to Idle or meeting-ended.

#### Scenario: User is in a meeting and microphone becomes quiet
- **GIVEN** user is in an active meeting, microphone is active (Active state), and a full 1500-frame speech window has been accumulated (15 s of actual speech)
- **WHEN** the sliding window average RMS falls below QUIET_RMS_F32 (−30 dBFS / 0.0316)
- **THEN** a single system notification toast is emitted with title "Quiet microphone" and body "{} is very quiet" (where {} is the device name)
- **THEN** the notification is suppressed for the remainder of the meeting
- **THEN** `notified_once` flag is set to true and persists until recording phase transitions to Idle or meeting-ended

#### Scenario: Recording stops (meeting-ended)
- **GIVEN** notification was previously emitted and `notified_once = true`
- **WHEN** recording phase transitions to Idle or meeting-ended
- **THEN** `notified_once` flag is cleared and reset to false
- **THEN** system notifications are allowed to fire again in future meetings

### Requirement: Consent gate remains unchanged

The system SHALL continue to respect existing notification consent settings. The mic-turn-quiet-notification feature does not modify the consent gate logic; it only respects the persisted state of `show_quiet_mic_notification`.

#### Scenario: User enables notifications via the toggle
- **GIVEN** all three fields (`consent_given`, `system_permission_granted`, `show_recording_started`, `show_recording_stopped`) were false before switching ON
- **WHEN** user switches Notifications toggle ON in Preferences
- **THEN** all four fields become `true` and persist

#### Scenario: User disables notifications via the toggle
- **GIVEN** all four fields were true before switching OFF
- **WHEN** user switches Notifications toggle OFF in Preferences
- **THEN** all four fields become `false` and persist

### Requirement: Tauri event emission

The system SHALL emit Tauri events:
- `mic-turn-quiet` with payload `{ device_name, rms_level, threshold_db, timestamp }` — fired once on first crossing from Active→Quiet with a full window.
- `mic-turn-recovered` with payload `device_name` — fired on transition Quiet→Active while `notified_once == false`.

#### Scenario: Emit mic-turn-quiet event
- **GIVEN** new_state == Quiet and `!self.notified_once`
- **WHEN** processing frame through tracker
- **THEN** `self.emitter.emit_mic_turn_quiet(device_name, rms, QUIET_RMS_DBFS, 0)` is called exactly once per meeting

### Requirement: Tauri event emission for recovery

The system SHALL emit `mic-turn-recovered` when transitioning back to Active after being Quiet.

#### Scenario: Recovery transition Quiet → Active
- **GIVEN** new_state == Active and previous `last_state == Quiet`
- **WHEN** processing frame through tracker
- **THEN** `self.emitter.emit_mic_turn_recovered(device_name)` is called exactly once per meeting

### Requirement: No in-app chip UI

The system SHALL NOT display any in-app chip, banner, or persistent UI element for mic-turn-quiet-notification. All notification delivery is native OS toast only.

#### Scenario: Chip removal verification
- **GIVEN** `RecordingStatusBar.tsx` contains amber `data-testid="mic-quiet-chip"` and `aria-live="polite"`
- **WHEN** chip handlers (`useRef`, `stopPropagation`, `onClickCapture`) removed
- **THEN** no chip elements exist in the compiled output
