## Why

A binary analysis of a competing meeting-assistant app (reverse-engineered
locally; name deliberately omitted — this repo is public) produced the
following findings about how it detects calls and calendar data:

- It knows the user's calendar through an OAuth integration (IPC channels
  for calendar connection, listing, and event management; backend endpoints
  for the calendar integrations).
- It detects calls by monitoring active apps and audio activity through native
  modules that enumerate windows, capture audio activity, and capture system
  audio; tracks calls by known executable names (Zoom, Teams, Slack, Discord,
  Webex, Google Meet, Skype), and shows "Meeting detected" bar notifications
  that link the live call to an overlapping calendar event (an IPC call
  associating the detected call with an overlapping calendar event).
- The known-call list is broad (Zoom, Teams, Slack, Discord, Webex, Google
  Meet) and does not appear to require a WebRTC media connection the way
  Meetily does.
- It runs a per-call phase machine (Live / MicrophoneOnly / SoundOnly / Over
  / None per executable): a mid-call microphone dropout reads as SoundOnly,
  not Over, so the recording keeps going; the stop is tied to the Over state
  or an explicit auto-stop reason, and each call is tracked independently.

## What Changes

This change adopts the explored directions Thread A and Thread B. Thread C
(calendar as a soft signal) is recorded as a potential future improvement
and is out of scope.

1. Per-call state robustness (Thread A): each call is tracked with its own
   phase (Live / SoundOnly / Over) derived from signal history with
   hysteresis. A transient single-signal drop mid-call reads as SoundOnly,
   the recording continues; the exit signal dropping (the audio/capture
   signal that established entry) starts a single 15 s
   per-call exit debounce; recovery before expiry returns the call to Live;
   expiry fires Over and a meeting-ended event. The stable/transient debounce
   split and the post-exit re-entry suppression are removed.

2. Known-call vendor widening (Thread B): the capture-session process
   allowlist extends from browsers to known-call executables (Zoom, Teams,
   Slack, Discord, Webex, Skype). For those vendors process identity
   replaces the signaling conjunction: a known-call process holding an
   active capture session is a sufficient entry signal. Per-vendor network
   signaling adapters were explored and rejected.
