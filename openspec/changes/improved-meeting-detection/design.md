# Design

## Context

Current Meetily capability (`meeting-auto-detect`):

- Entry gate is vendor-neutral: a `CallSignalingPort` adapter reports an active
  call-signaling connection (v1: Meet adapter's Google-CIDR TCP check) AND a
  browser process holds an `AudioSessionStateActive` WASAPI capture session.
  For TCP TURN relay, the TURN CIDR check alone is sufficient.
- The window title is NOT consulted for entry; it is a best-effort decorator
  (`MeetingTitleExtractorPort`).
- Detection fires only for connections that first appear after the detector
  starts (conservative app-start state).

Reference-app findings (from local binary analysis):

- Detects calls by active-app and audio-activity monitoring, with a known-call
  list (zoom, Teams, Slack, Discord, Webex, Google Meet, Skype).
- Links a detected call to an overlapping calendar event.
- Has a Google Calendar integration with OAuth (list upcoming meetings, join
  calendar meetings, link a meeting to a calendar event).
- Runs a per-call phase machine (Live / MicrophoneOnly / SoundOnly / Over /
  None per executable). A mid-call microphone dropout reads as SoundOnly, not
  Over, so the recording keeps going; the stop is tied to the Over state or an
  explicit auto-stop reason. Each call is tracked independently, so the next
  call re-detects fresh from the live-call list.

## Comparison relevant to the user's concerns

The user has two real concerns:

1. Recording ends abruptly mid-call.
2. Recording does not start on the next call.

Meetily's current exit logic uses one debounce clock keyed on the browser
capture signal (`has_browser_capture_session`). If capture drops mid-call — even
briefly while the call is still live — the debounce starts: 4 s for calls the
adapter classified as stable, 15 s otherwise. If capture does not return before
the debounce expires, Meetily emits MeetingEnded and the recording stops even
though the meeting is ongoing. After MeetingEnded, Meetily requires a full
signal drop before a new connection can be stamped as a new call, and it holds
re-entry suppressed while a persistent signal is present. That machinery is what
produces both concerns: a mid-call hiccup stops the recording, and a persistent
signal blocks the next call from being detected.

The reference-app phase model handles both differently. Because each call is
tracked with its own phase, a transient mic dropout reads as SoundOnly, not Over,
so the recording continues. The stop is tied to Over or an explicit auto-stop
reason. Each call is tracked independently, so the next call re-detects fresh
without any suppression machinery waiting for a full signal drop.

Since the user accepts firing in the lobby (waiting room), false positives are
not the binding constraint. The binding constraint is state-management
robustness: no premature stop mid-call, and clean re-entry for the next call.

## Goals / Non-Goals

Goals: broader call detection coverage (more vendors), calendar-aware detection,
robustness of the entry gate against premature mid-call stops and blocked
next-call entry.

Non-Goals: calendar as a hard detection requirement (calendar data is advisory),
reproducing the reference app's UI, changing the recording lifecycle beyond what
the detector events already drive.

## Decisions

D1: The entry gate stays as the hard requirement; calendar data is advisory only.

D2: Candidate directions to investigate: (a) extend the known-call list with
per-vendor adapters behind `CallSignalingPort`; (b) use calendar events as a
soft signal to suggest a linked meeting; (c) add audio-activity signal to the
gate for calls that establish no signaling connection.

D3: State-machine robustness is in scope: the capture-drop exit debounce and the
post-exit re-entry suppression should be examined against the phase-machine
behavior (transient mic dropout must not end the recording; a new call must
re-enter without waiting for a full signal drop).

## Risks

- Broadening the gate may arm false positives (green-room / lobby). The user
  has indicated this is acceptable.
- Calendar matching may mislink events to the wrong call.
- Relaxing the exit debounce may delay meeting-ended detection on genuine leaves.

## Test doubles for the two models

Mock 1 — Meetily single-clock model. One debounce clock keyed on
`has_browser_capture_session`. Debounce is 4 s for stable-mic calls, 15 s
otherwise. After MeetingEnded, an observed full signal drop plus 20 s of
post-exit suppression is required before a new connection can be stamped as a
new call. This is the existing implementation in
`frontend/src-tauri/src/detection/windows.rs` and
`frontend/src-tauri/src/use_cases/meeting_detection.rs`, with
`DetectorSettings::default()` (debounce_duration 15 s,
`stable_udp_debounce_duration` 4 s) and poll interval 2 s from `lib.rs`.

Mock 2 — Reference-app per-call phase model. Each executable tracked
independently with its own phase state: Live / MicrophoneOnly / SoundOnly / Over
/ None. A transient mic dropout reads as SoundOnly, not Over, so the recording
continues. Stop is tied to Over or an explicit auto-stop reason. Each call
tracked independently, so the next call re-detects fresh from the live-call
list without any suppression machinery.

Both mocks implement `MeetingDetectorPort` (`current_state()` returning
`DetectorObservation`, plus `notify_exit()`) so they can drive
`step_detector()` deterministically without real sleeps. This change drops
Mock 1 (the single-clock 4 s / 15 s model) and keeps only the per-call
phase model (Mock 2); the test-only doubles in
`frontend/src-tauri/src/detection/fake.rs` are updated (Mock 1's
`stable_capture` construction removed) as part of task 4.3.

## Internet disconnect / WiFi reconnect scenarios

An internet disconnect drops `signaling_active` (the signaling/WebRTC socket
goes down) while `has_browser_capture_session` (WASAPI) may stay true if the
call is still running locally — Chrome keeps capturing mic and speakers even
without internet. A WiFi reconnect restores `signaling_active`.

Scenario S0 — WiFi drops momentarily, bc stays true.

Mock 1: `signaling_active` → false. In the InCall branch,
`observation.has_browser_capture_session` is still true, so
`connection_lost_at` is cleared and the state stays InCall with no event.
The recording continues through the disconnect. On reconnect,
`signaling_active` → true and nothing changes. Mock 1 handles S0
correctly.

Mock 2: The phase does not change unless the app itself changes state.
The call stays Live. Reconnect returns to Live. No debounce, no
state to reset. Mock 2 handles S0 correctly.

Scenario S1 — Disconnect mid-call, reconnect before debounce expires.

Mock 1: At disconnect, `signaling_active` → false so `has_meet_connection` →
false. In the InCall branch of `step_detector()`, `observation.has_browser_capture_session`
is still true, so `connection_lost_at` is cleared and the state stays InCall with
no event. The recording continues. On reconnect, `signaling_active` → true and
nothing changes. Mock 1 handles S1 correctly.

Mock 2: Disconnect does not change the per-call phase unless the app itself
changes state; the call stays Live (or SoundOnly if the app pauses media).
Reconnect returns to Live. No debounce, no state to reset. Mock 2 handles S1
correctly.

Scenario S2 — Disconnect mid-call, WASAPI capture also drops, reconnect after
debounce expires.

Mock 1: At disconnect both signals false. `connection_lost_at` starts. If
`stable_capture` is true, debounce is 4 s; otherwise 15 s. If reconnect happens
after the debounce expires, `MeetingEnded` fires and the recording stops even
though the meeting continued. This is the premature-stop failure mode. After
MeetingEnded, `notify_exit()` arms `post_exit_suppress_reentry`; on reconnect
the signal may be persistent so re-entry stays suppressed until an observed full
signal drop, which can block the next call.

Mock 2: Phase transitions to SoundOnly or Over depending on app behavior during
the disconnect. If Over, stop fires deliberately. If SoundOnly, recording
continues. On reconnect, phase returns to Live and the call resumes. Re-entry
for the next call is independent and fresh. No premature stop unless the app
itself reached Over.

Scenario S3 — WiFi reconnect while signal never fully dropped.

Mock 1: `post_exit_suppress_reentry` stays armed; `connection_first_seen_at`
remains None; a persistent signaling connection is treated as background traffic
and re-entry is blocked until an observed `!has_conn` poll. This is the
missed-next-call failure mode.

Mock 2: No suppression. The next call re-detects from the live-call list
regardless of prior signal history.

Observation: Mock 1's failure modes are both consequences of the single shared
debounce clock plus the post-exit suppression. Mock 2 avoids both because each
call has independent phase state and there is no shared debounce or suppression
gate between calls.

## Decisions (resolved — Thread A)

### Phase mapping: Option 2 (history-derived phase)

Rejected Option 1 (direct signal-to-phase mapping): every `bc` flicker would flip
the phase, so a transient WASAPI drop reads as `Over` and stops the recording —
exactly the user's #1 concern (premature mid-call stop).

Rejected Option 3 (decoration-only): adds a phase label but changes no behavior,
so it fixes neither concern.

Adopted Option 2: phase derived from signal history with hysteresis.
- Entry signal active (`signaling_active && bc` for Meet calls; `known_call_capture` for
  native known-call calls) → `Live`
- The exit signal (the audio/capture signal that established entry: `bc` for Meet calls,
  `known_call_capture` for native calls) drops → start the single per-call exit timer;
  recording continues (SoundOnly) while the timer runs
- Exit signal returns before expiry → back to `Live`, no event
- Timer expires without recovery → `Over`, `MeetingEnded` fires

Each call is tracked independently with its own phase, so the next call re-detects
fresh — no shared debounce, no post-exit suppression. This directly resolves both
user concerns: transient hiccups don't stop the recording, and a new call isn't
blocked by prior signal history. A single 15 s per-call debounce replaces the former
4 s / 15 s adaptive split and the `exit_stable_latch` machinery; exit is driven by the
audio/capture signal that established entry, so Meet calls exit on `bc` drop and native
known-call calls exit on `known_call_capture` drop — one unified rule, not two.

**Turn-path consequence:** the former 4 s TURN exit path (`has_turn_connection()` as exit
signal) is subsumed by this same rule: capture-session state is the sole exit signal
(D2 asymmetric), so a TURN-relay call now exits via capture drop after the single 15 s
debounce rather than via relay drop after 4 s. The entry-side TURN OR-term is removed —
the TCP TURN scan was decommissioned 2026-08-26 because its CIDR ranges overlapped general
Google Cloud hosting and produced persistent false-positive entries (real Meet media is
UDP and never appears in the TCP table). Entry is `has_conn = (signaling_active && bc)
|| known_call_capture`; exit signal per call is `bc || known_call_capture` (equivalently:
the capture term that established entry — for a Meet call `known_call_capture` is false
so the OR collapses to `bc`, and vice versa).

**Pinned implementation shape (closing the bc-vs-known_call_capture ambiguity):**
`known_call_capture` is a NEW boolean field on `DetectorObservation`, produced by the
same WASAPI enumeration pass that produces `bc` but matched against
`KNOWN_CALL_PROCESSES` instead of `BROWSER_PROCESSES`. `has_browser_capture_session()`
does NOT widen — a known-call process + coincidental Google TCP must not satisfy the
Meet conjunction. Entry becomes `has_conn = (signaling_active && bc) || known_call_capture`;
exit signal per call is `bc || known_call_capture` (equivalently: the capture term that
established entry — for a Meet call `known_call_capture` is false so the OR collapses to
`bc`, and vice versa).

**Why removing post-exit suppression does NOT re-arm spurious re-detects for idle
native apps (closing the suppression × Thread B interaction):** `MeetingEnded` only
fires after the exit signal has been absent for the full 15 s debounce. An idle
known-call app that holds its capture session continuously therefore never triggers
`MeetingEnded` in the first place (the debounce never starts), so it cannot
re-fire `meeting-detected` after an exit. After a genuine `MeetingEnded` (capture
absent 15 s), immediate re-entry eligibility requires capture to have returned —
which is a new call, not an idle app. The removed `post_exit_suppress_reentry`
guarded a failure mode that the unified capture-drop exit rule makes unreachable;
its removal is safe under Thread B's entry shape.

### Debounce and re-entry values

Single per-call exit debounce of 15 s. Rationale: absorbs the empirically
observed ~10 s WASAPI `Inactive` transients (Chrome mic re-acquisition) with
5 s margin, and fires promptly enough on a genuine leave. **Empirical basis
for the ~10 s transient ceiling: observed during smoke testing; documented
in archive 2026-05-19 design.md:39 / spec.md:8**. The ~10 s figure is a
machine-specific observation, not a published specification; it is the highest
transient we observed, not a proven ceiling.** One timer per call — the
stable/transient split (4 s / 15 s) and the `exit_stable_latch` immutability
machinery are dropped; with per-call phase the value cannot flip mid-debounce
because the phase doesn't change until the timer expires.

**Empirical basis for removing the 4 s stable path and
`STABLE_CONFIDENCE_WINDOW` (20 s):** the 4 s value was chosen to absorb the
~1 s `getUserMedia` release lag on "Leave call" (Chrome/Edge; ~1 s per archive
2026-05-19, ~2 s upper observation) plus 2 s poll granularity plus margin;
`STABLE_CONFIDENCE_WINDOW` was set to 20 s to
distinguish a call that held capture for ≥20 s (genuine) from one that
captured for <20 s (pathologically short/flaky). Both were reasonable but
empirically unvalidated — the reference app uses no confidence window at
all, and the per-call phase model makes the stability classification
redundant (the phase only reaches `Over` when the debounce expires, so there
is no separate "stable" classification to latch). The removal is safe
because: (1) the 15 s single debounce is the conservative direction for
transient-prone setups (longer wait before ending); (2) the worst case
(every exit takes 15 s instead of 4 s) is an acceptable latency cost for
eliminating the premature-stop failure mode the user flagged as their
primary concern; (3) `STABLE_CONFIDENCE_WINDOW`'s 20 s threshold has no
independent empirical basis beyond "a real meeting holds capture for
minutes", which the per-call phase model preserves by not ending the call
unless the debounce expires.

No post-exit suppression. After `Over` → `MeetingEnded`, a fresh connection
(stamped after `detector_start`) is immediately entry-eligible — no requirement
to observe a full `!has_conn` poll first. The D15 pre-existing gate still blocks
a connection that was present at detector start.

### Reference-app phase-machine mapping table (why MicrophoneOnly/None are dropped)

The reference app's five-state machine (Live / MicrophoneOnly / SoundOnly / Over /
None per executable) informs this change's three-state Live / SoundOnly / Over
subset. Mapping of reference states to signal conditions:

| Reference state | Signal condition | Behavior in this change |
|---|---|---|
| Live | capture signal active, entry satisfied | Recording runs normally |
| MicrophoneOnly | mic track enabled but audio not system-captured | Dropped — Meetily captures system+mic together; no separate mic-only state |
| SoundOnly | capture signal dropped mid-debounce (transient) | Debounce running, recording continues, no event |
| Over | capture signal absent past debounce | `meeting-ended` fires, recording stops |
| None | no call present | `Idle` |

Dropped states and dropped path: `MicrophoneOnly` and `None` have no separate phase in this change's state machine — `MicrophoneOnly` is subsumed into `Live`/`SoundOnly` via capture-session state (the detector observes capture, not mic-track enabled), and `None` collapses into `Idle`. The reference app's "explicit auto-stop reason" path (user-manual stop) remains out of scope here — detector events still drive recording start/stop; manual stop goes through the normal `stop_recording` path.

## Thread B observations (tasks 2.1, 2.3)

Question 2.1 — can per-vendor `CallSignalingPort` adapters adopt the
known-call list? No. Code evidence:

- The port trait (`ports/call_signaling.rs`) is the vendor seam, but its own
  doc states a second vendor adapter arrives together with a
  `Vec<dyn CallSignalingPort>` aggregator only "when a real second caller
  exists" — the aggregator does not exist yet; `lib.rs:952` wires the single
  `MeetSignalingAdapter` (Google-CIDR TCP check).
- Entry is `has_conn = signaling_active && bc` and `bc` is restricted to
  `BROWSER_PROCESSES` (chrome/msedge/firefox/brave,
  `detection/browser_process.rs`). A native known-call executable
  (zoom/teams/slack/discord/webex/skype) satisfies neither signal: not a
  browser process (`bc=false`) and no Google-CIDR connection
  (`signaling=false`). Adopting the known-call list therefore cannot be done
  inside `CallSignalingPort` alone — the process/capture seams are the ones
  that must widen.
- Per-vendor CIDR tables re-arm the false-positive class that killed the
  TURN arm (2026-08-26): vendor CIDRs overlap general cloud hosting. The
  reference app does not consult the network table at all for its known-call
  vendors — it uses active-app identity plus audio activity.

Question 2.3 — does an audio-activity signal widen the gate beyond signaling
connections? Yes. `bc` (an `AudioSessionStateActive` WASAPI capture session
held by a process in the allowlist) is already an audio-activity signal; it
is currently ANDed into entry and used alone for exit. Extending the
allowlist from `BROWSER_PROCESSES` to a known-call executable list makes
"known-call process holds an active capture session" a sufficient in-call
discriminator for those vendors: process identity replaces vendor signaling,
and exit on the audio/capture signal drop (`bc` for Meet calls, `known_call_capture`
for native calls) applies unchanged, now unified at the single 15 s per-call debounce.
This is exactly the coverage for calls that establish no signaling
connection — the open question from Thread A is answered yes. Caveat: the
~1–2 s capture-release timing observed for Chrome/Meet is unverified for
native apps; the debounce value must be re-validated against zoom/teams
before tightening. **Design note: capture-release timing for native apps
(zoom/teams/slack/etc.) is unverified; re-validate against observed
release lags before tightening the exit debounce.**

Verdict (Thread B): widen the process/capture seams to known-call
executables. Do NOT add per-vendor signaling adapters.

## Thread C observations (task 2.2)

No calendar integration exists anywhere in this codebase. Census: zero OAuth
infrastructure, zero calendar API client, zero event fetch. The only
near-misses are a `Notification::meeting_reminder` constructor
(`notifications/types.rs:262`) that nothing calls, a
`show_meeting_reminders` settings flag gating that dead path, and UI
decoration (lucide `Calendar` icon imports; "Calendar integration" as sample
note content in `notes/[id]/page.tsx`).

Adopting calendar as a soft signal therefore means building the entire
Google OAuth integration (connect/token storage/event fetch/overlap match)
before any precision question can even be tested. The reference app's flow
of associating a detected call with an overlapping calendar event sits on top
of dedicated IPC channels and backend endpoints. Against this change's binding
constraint — state management robustness for the recording lifecycle —
calendar is orthogonal and large. Precision risk (mislinking a live call to
the wrong overlapping event) is real but moot without the substrate.

Verdict (Thread C): defer. Record calendar-as-soft-signal as a future
direction; this change's detection scope stays vendor/process/audio based.
Meeting names continue to come from the title extractor
(`detection/titles/meet.rs`), not from calendar.
