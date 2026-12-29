## Why

Meetily lacks a user-facing way to notify users when their microphone is too quiet during recording sessions. Users currently don't know if their mic is working properly until they start recording, leading to poor-quality recordings that require manual review. This feature would provide proactive feedback to help users configure their audio equipment before recording begins or during sessions.

## What Changes

- Add a new notification system that monitors microphone input levels during recording sessions
- Display a persistent amber notification chip in the RecordingStatusBar when microphone levels remain below a configurable threshold for a defined duration
- Allow configuration of quiet threshold and duration through notification settings
- Implement a "dismiss" action that opens sound settings or device selection UI

## Capabilities

### New Capabilities
- **mic-quiet-notification**: A system that monitors microphone input levels and notifies users when levels are consistently too quiet, with UI elements to address the issue

### Modified Capabilities
- **RecordingStatusBar**: Will extend the existing recording status display to include microphone level indicators and notification chips

## Impact

- **Frontend**: New UI components in DeviceSelection and RecordingStatusBar components
- **Backend**: New audio monitoring logic in the pipeline and recording manager
- **Notifications**: New notification type and preference settings
- **Audio Pipeline**: New RMS calculation and quiet detection logic

This change enables proactive microphone quality assurance without disrupting existing recording workflows.
</think>
<tool_call>
<function=write>
<parameter=content>
## Why

Meetily lacks a user-facing way to notify users when their microphone is too quiet during recording sessions. Users currently don't know if their mic is working properly until they start recording, leading to poor-quality recordings that require manual review. This feature would provide proactive feedback to help users configure their audio equipment before recording begins or during sessions.

## What Changes

- Add a new notification system that monitors microphone input levels during recording sessions
- Display a persistent amber notification chip in the RecordingStatusBar when microphone levels remain below a configurable threshold for a defined duration
- Allow configuration of quiet threshold and duration through notification settings
- Implement a "dismiss" action that opens sound settings or device selection UI

## Capabilities

### New Capabilities
- **mic-quiet-notification**: A system that monitors microphone input levels and notifies users when levels are consistently too quiet, with UI elements to address the issue

### Modified Capabilities
- **RecordingStatusBar**: Will extend the existing recording status display to include microphone level indicators and notification chips

## Impact

- **Frontend**: New UI components in DeviceSelection and RecordingStatusBar components
- **Backend**: New audio monitoring logic in the pipeline and recording manager
- **Notifications**: New notification type and preference settings
- **Audio Pipeline**: New RMS calculation and quiet detection logic

This change enables proactive microphone quality assurance without disrupting existing recording workflows.