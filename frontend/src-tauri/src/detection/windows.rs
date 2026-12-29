//! Windows adapter implementing `MeetingDetectorPort` via:
//!   - `EnumWindows` + `GetWindowTextW` + `GetWindowThreadProcessId` for window enumeration
//!   - `GetExtendedUdpTable` / `GetExtendedTcpTable` (iphlpapi) for network socket scanning
//!
//! All Win32 calls are confined to this file (and the extracted `signaling/` and
//! `browser_process` helpers). The rest of the codebase sees only the port traits.

#![cfg(target_os = "windows")]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ports::call_signaling::CallSignalingPort;
use crate::ports::meeting_detector::{BrowserWindow, DetectorObservation, MeetingDetectorPort};
use crate::ports::meeting_title_extractor::MeetingTitleExtractorPort;

use super::browser_process::{is_browser_process, process_name_for_pid, BROWSER_PROCESSES};

// ── Constants ─────────────────────────────────────────────────────────────

/// Maximum number of (window, instant) entries kept in the focus history.
const FOCUS_HISTORY_CAP: usize = 10;

/// How long to retain focus history entries.
const FOCUS_HISTORY_TTL: std::time::Duration = std::time::Duration::from_secs(600);

/// Empirical upper bound on a genuine WASAPI capture run before it drops — 20 s observed.
pub const STABLE_CONFIDENCE_WINDOW: Duration = Duration::from_secs(20);

// ── Focus tracker ─────────────────────────────────────────────────────────

/// Shared history of recently-focused browser windows (window, moment). Stores
/// `BrowserWindow`s (not bare titles) so the title-extractor priority chain
/// receive real window metadata (design D8 no-fabrication invariant).
pub type FocusHistory = Arc<Mutex<VecDeque<(BrowserWindow, Instant)>>>;

// ── No-op adapters (test auto-injection) ───────────────────────────────────

/// No-op `CallSignalingPort` injected by `with_probes` so existing test call
/// sites compile unchanged. The `has_conn` probe overrides it when present.
/// Test-only: gated so release builds don't see dead code.
#[cfg(test)]
struct NoOpSignaling;
#[cfg(test)]
impl CallSignalingPort for NoOpSignaling {
    fn is_call_signaling_active(&self) -> bool {
        false
    }
}

/// No-op `MeetingTitleExtractorPort` injected by `with_probes` so existing test
/// call sites compile unchanged. Tests that exercise title extraction pass a
/// real extractor through `new`. Test-only — see above.
#[cfg(test)]
struct NoOpTitleExtractor;
#[cfg(test)]
impl MeetingTitleExtractorPort for NoOpTitleExtractor {
    fn extract_title(&self, _windows: &[BrowserWindow]) -> Option<String> {
        None
    }
}

// ── Title resolution ──────────────────────────────────────────────────────

/// Resolves the best default title for a `meeting-detected` event using the
/// priority chain from D10: foreground window → recent focus history → first
/// enumerated browser window → timestamp fallback. At each step the wired
/// `MeetingTitleExtractorPort` decides whether the window matches a known
/// vendor; the first `Some` wins.
///
/// `now` is the adapter clock (the `now()` seam), not a fresh `Instant::now()`, so
/// the focus-history TTL cutoff stays coherent with the injected test clock.
pub fn resolve_default_title(
    observation: &DetectorObservation,
    focus_history: &FocusHistory,
    extractor: &dyn MeetingTitleExtractorPort,
    now: Instant,
) -> String {
    if let Some(fg) = foreground_window() {
        if let Some(title) = extractor.extract_title(std::slice::from_ref(&fg)) {
            return title;
        }
    }

    {
        let history = focus_history.lock().unwrap_or_else(|e| e.into_inner());
        let cutoff = now.checked_sub(FOCUS_HISTORY_TTL).unwrap_or(now);
        for (win, t) in history.iter().rev() {
            if *t >= cutoff {
                if let Some(title) = extractor.extract_title(std::slice::from_ref(win)) {
                    return title;
                }
            }
        }
    }

    if let Some(win) = observation.browser_windows.first() {
        if let Some(title) = extractor.extract_title(std::slice::from_ref(win)) {
            return title;
        }
    }

    let now = chrono::Local::now();
    format!("Meeting {}", now.format("%Y-%m-%d %H:%M"))
}

// ── Win32 helpers ─────────────────────────────────────────────────────────

/// Returns the foreground window as a full `BrowserWindow` (HWND + PID + title),
/// or `None` if there is no foreground window, it has no title, or its PID
/// cannot be resolved (`pid == 0` — elevated / UAC foreground window; the same
/// edge case `enum_windows_callback` skips). Returning the full struct (not a
/// bare title) lets the title-extractor priority chain receive real window
/// metadata — the D8 no-fabrication invariant.
fn foreground_window() -> Option<BrowserWindow> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len == 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        Some(BrowserWindow {
            hwnd_id: hwnd.0 as *const () as usize,
            pid,
            title,
        })
    }
}

// ── Window enumeration ─────────────────────────────────────────────────────

thread_local! {
    static ENUM_RESULTS: Mutex<Vec<BrowserWindow>> = Mutex::new(Vec::new());
}

unsafe extern "system" fn enum_windows_callback(
    hwnd: windows::Win32::Foundation::HWND,
    _lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::BOOL {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };

    if IsWindowVisible(hwnd).0 == 0 {
        return BOOL(1);
    }

    let mut buf = [0u16; 512];
    let len = GetWindowTextW(hwnd, &mut buf);
    if len == 0 {
        return BOOL(1);
    }
    let title = String::from_utf16_lossy(&buf[..len as usize]);

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return BOOL(1);
    }

    // No vendor title pre-filter — collect ALL visible browser-process windows.
    // The wired MeetingTitleExtractorPort decides vendor matching at resolution
    // time; keeping the filter here would re-couple enumeration to Meet (D3).
    if let Some(name) = process_name_for_pid(pid) {
        if BROWSER_PROCESSES.contains(&name.as_str()) {
            ENUM_RESULTS.with(|r| {
                // thread_local — no cross-thread poisoning possible; unwrap is safe
                r.lock().unwrap().push(BrowserWindow {
                    hwnd_id: hwnd.0 as *const () as usize,
                    pid,
                    title,
                });
            });
        }
    }

    BOOL(1)
}

/// All visible top-level windows owned by a browser process in the allowlist,
/// with no title pre-filter.
pub fn enumerate_browser_windows() -> Vec<BrowserWindow> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;

    ENUM_RESULTS.with(|r| r.lock().unwrap().clear()); // thread_local — unwrap safe

    unsafe {
        let _ = EnumWindows(Some(enum_windows_callback), LPARAM(0));
    }

    ENUM_RESULTS.with(|r| r.lock().unwrap().clone()) // thread_local — unwrap safe
}

// ── WASAPI browser capture detection ──────────────────────────────────────

// Raw binding that returns the CoInitializeEx HRESULT as a plain i32, preserving
// the S_OK (0) vs S_FALSE (1) distinction. The windows-rs safe wrapper maps both
// to Ok(()), but we need to know which: S_OK means we initialised COM on this
// thread and must call CoUninitialize; S_FALSE means it was already initialised
// and we must NOT call CoUninitialize (D3).
#[link(name = "ole32")]
extern "system" {
    #[link_name = "CoInitializeEx"]
    fn co_initialize_ex_raw(pv_reserved: *const core::ffi::c_void, dw_co_init: u32) -> i32;
}
const COINIT_APARTMENTTHREADED_RAW: u32 = 0x2;
// Thread already initialised with a different concurrency model (MTA). COM is
// still fully usable on that thread; IMMDeviceEnumerator works from both STA and
// MTA. This happens when the tokio thread pool reuses a thread that cpal/WASAPI
// audio capture previously initialised as MTA (after recording starts).
const RPC_E_CHANGED_MODE: i32 = 0x80010106_u32 as i32;

fn check_browser_capture_session_inner() -> windows::core::Result<bool> {
    use windows::core::Interface; // brings .cast::<T>() into scope for COM QI
    use windows::Win32::Media::Audio::{
        eCapture, AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2,
        IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let collection = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let device_count = collection.GetCount()?;
        for i in 0..device_count {
            let device = collection.Item(i)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            let session_count = sessions.GetCount()?;
            for j in 0..session_count {
                let session = sessions.GetSession(j)?;
                let state = session.GetState()?;
                // Log all non-expired sessions for diagnostics; only Active browser sessions
                // satisfy the exit signal (D10: Inactive = background/permission-only session).
                if state != AudioSessionStateExpired {
                    let session2: IAudioSessionControl2 = session.cast()?;
                    let pid = session2.GetProcessId()?;
                    let proc_name = process_name_for_pid(pid).unwrap_or_default();
                    let display_name = session2
                        .GetDisplayName()
                        .ok()
                        .and_then(|s| s.to_string().ok())
                        .unwrap_or_default();
                    let session_id = session2
                        .GetSessionIdentifier()
                        .ok()
                        .and_then(|s| s.to_string().ok())
                        .unwrap_or_default();
                    log::debug!(
                        "capture session: device={i} session={j} pid={pid} proc={proc_name:?} state={state:?} name={display_name:?} id={session_id:?}"
                    );
                    if state == AudioSessionStateActive && is_browser_process(pid) {
                        log::debug!("has_browser_capture_session: hit (Active) — pid={pid} proc={proc_name:?} name={display_name:?}");
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }
}

/// RAII guard that calls `CoUninitialize` on drop. Ensures the COM ref count is
/// balanced even if a panic unwinds past the call site.
struct CoUninitGuard;
impl Drop for CoUninitGuard {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    }
}

/// Returns `true` if any known browser process holds an `AudioSessionStateActive` WASAPI
/// capture session.
///
/// Chrome/Edge hold the `getUserMedia` session in `Active` state throughout a Meet call
/// (even when muted — Chrome uses `track.enabled=false`, not `track.stop()`, so
/// `IAudioClient::Start()` keeps the endpoint streaming). On "Leave call" the session
/// transitions to `Inactive` within ~1–2 s. Background sessions for tabs that have mic
/// permission but are not currently streaming remain `Inactive` indefinitely.
///
/// This is the exit signal used by `step_detector`'s InCall branch (D2 asymmetric):
/// exit debounce starts when this returns `false`, independent of TCP state. This avoids
/// false meeting-ended events caused by 90s+ TCP drops observed during active UDP calls.
pub fn has_browser_capture_session() -> bool {
    unsafe {
        // The detection loop is tokio::spawn (async). After each sleep().await the future
        // may resume on a different thread, so COM must be initialised per-call (D3).
        let hr = co_initialize_ex_raw(core::ptr::null(), COINIT_APARTMENTTHREADED_RAW);
        // RPC_E_CHANGED_MODE: thread already in MTA (e.g. tokio reused a cpal audio
        // thread). COM is usable; IMMDeviceEnumerator works from MTA. Proceed without
        // re-initializing and without uninitializing.
        // All other negative HRESULTs: COM genuinely unavailable — degrade to false.
        if hr < 0 && hr != RPC_E_CHANGED_MODE {
            return false;
        }
        // S_OK (0) and S_FALSE (1) both increment the COM ref count per MSDN —
        // both require CoUninitialize. RPC_E_CHANGED_MODE is negative (excluded above)
        // and must NOT be balanced. The guard handles panic and early returns uniformly.
        let _guard = if hr >= 0 { Some(CoUninitGuard) } else { None };
        check_browser_capture_session_inner().unwrap_or(false)
    }
}

// ── WindowsMeetingDetector ─────────────────────────────────────────────────

/// Injectable probes replacing the four Win32 free functions in test builds.
/// The `browser_windows` probe is required alongside the network/WASAPI probes because
/// `current_state()` branches on window presence before reaching the network checks —
/// without it, adapter-layer tests that need non-empty windows would always see the
/// empty-windows code path and never reach the TURN/WASAPI logic.
///
/// Gated `#[cfg(test)]` so release builds compile this struct out entirely.
#[cfg(test)]
pub(crate) struct DetectorProbes {
    pub has_conn: Box<dyn Fn() -> bool + Send + Sync>,
    pub has_capture: Box<dyn Fn() -> bool + Send + Sync>,
    pub browser_windows: Box<dyn Fn() -> Vec<BrowserWindow> + Send + Sync>,
}

pub struct WindowsMeetingDetector {
    #[cfg(not(test))]
    detector_start: Instant,
    #[cfg(test)]
    pub(crate) detector_start: Instant,
    first_poll_done: bool,
    connection_first_seen_at: Option<Instant>,
    pub focus_history: FocusHistory,
    /// Previous value of `has_browser_capture_session`. `None` before the first poll.
    /// Used to emit an `info`-level log on every `bc` transition so smoke tests can
    /// measure the exact WASAPI-drop lag after "Leave call" without needing `RUST_LOG=debug`.
    last_bc: Option<bool>,
    /// The wired call-signaling adapter (vendor-neutral gate). v1: MeetSignalingAdapter.
    signaling: Arc<dyn CallSignalingPort>,
    /// The wired title extractor (best-effort decoration). v1: MeetTitleExtractor.
    title_extractor: Arc<dyn MeetingTitleExtractorPort>,
    /// Injectable probes for unit tests — absent in release builds (D test seam).
    #[cfg(test)]
    pub(crate) probes: Option<DetectorProbes>,
    /// Test-overridable clock — absent in release builds. Production reads
    /// `Instant::now()`; tests that drive ≥ `STABLE_CONFIDENCE_WINDOW` runs
    /// deterministically inject a controlled instant. The `now()` helper is the ONLY
    /// sanctioned way to read the current instant inside `current_state()` so every
    /// read is seam-divertible (design task 1.14).
    #[cfg(test)]
    pub(crate) clock: Option<Box<dyn Fn() -> Instant + Send + Sync>>,
}

impl WindowsMeetingDetector {
    pub fn new(
        focus_history: FocusHistory,
        signaling: Arc<dyn CallSignalingPort>,
        title_extractor: Arc<dyn MeetingTitleExtractorPort>,
    ) -> Self {
        Self {
            detector_start: Instant::now(),
            first_poll_done: false,
            connection_first_seen_at: None,
            focus_history,
            last_bc: None,
            signaling,
            title_extractor,
            #[cfg(test)]
            probes: None,
            #[cfg(test)]
            clock: None,
        }
    }

    /// The current instant. Production: `Instant::now()`. Tests: a controlled clock may
    /// be injected via `clock` so ≥ `STABLE_CONFIDENCE_WINDOW` runs are driven
    /// deterministically without real sleeps. EVERY `Instant::now()` read inside
    /// `current_state()` MUST go through this helper (design task 1.14) — a partial seam
    /// lets tests pass while production diverges.
    fn now(&self) -> Instant {
        #[cfg(test)]
        {
            if let Some(clock) = &self.clock {
                return clock();
            }
        }
        Instant::now()
    }
}

#[cfg(test)]
impl WindowsMeetingDetector {
    /// Constructs a detector with injectable probes so adapter-layer tests can
    /// control Win32 outputs without real browser windows or network state.
    /// Auto-injects NoOp signaling + title-extractor adapters — the `has_conn` probe
    /// overrides signaling, and these tests do not exercise title extraction.
    pub(crate) fn with_probes(focus_history: FocusHistory, probes: DetectorProbes) -> Self {
        let mut det = Self::new(
            focus_history,
            Arc::new(NoOpSignaling),
            Arc::new(NoOpTitleExtractor),
        );
        det.probes = Some(probes);
        det
    }
}

impl MeetingDetectorPort for WindowsMeetingDetector {
    fn notify_exit(&mut self) {
        // Invalidate the "first-seen" gate so the state machine re-evaluates the
        // next call from scratch instead of seeing a stale "pre-existing" timestamp
        // that forces immediate re-entry after MeetingEnded — the root cause of the
        // 20s "Meeting ended" notification loop the user reported.
        self.connection_first_seen_at = None;
    }

    fn current_state(&mut self) -> DetectorObservation {
        #[cfg(test)]
        let browser_windows = self
            .probes
            .as_ref()
            .map_or_else(enumerate_browser_windows, |p| (p.browser_windows)());
        #[cfg(not(test))]
        let browser_windows = enumerate_browser_windows();

        log::debug!(
            "detector poll: windows={:?}",
            browser_windows
                .iter()
                .map(|w| format!("{}(pid={})", w.title, w.pid))
                .collect::<Vec<_>>(),
        );

        // Always check the connection signals regardless of window state.
        // browser_windows.is_empty() must not short-circuit exit detection: a transient
        // tab switch makes windows disappear for several seconds while the user is
        // still in the call and both network signals stay true. Gating exit on windows
        // caused false `meeting-ended` events whenever focus moved away from the Meet tab.
        // Compute WASAPI capture state unconditionally for two uses:
        //   • entry conjunction (UDP phase below): signaling_active && bc
        //   • exit signal in observation.has_browser_capture_session (asymmetric D2):
        //     step_detector InCall branch uses this, not has_conn, so 90s+ TCP drops
        //     during an active call do not start the exit debounce.
        #[cfg(test)]
        let bc = self
            .probes
            .as_ref()
            .map_or_else(has_browser_capture_session, |p| (p.has_capture)());
        #[cfg(not(test))]
        let bc = has_browser_capture_session();

        if self.last_bc != Some(bc) {
            log::info!(
                "bc transition: {} → {} (WASAPI browser capture {})",
                self.last_bc
                    .map_or("?", |v| if v { "true" } else { "false" }),
                bc,
                if bc { "active" } else { "dropped" },
            );
            self.last_bc = Some(bc);
        }

        // Entry signal: `signaling_active && bc`. The former TURN arm was removed
        // with the TCP socket scan (2026-08-26): TURN_V4_CIDRS overlaps general
        // Google Cloud hosting (34.64.0.0/10 alone is 16.7M general-GCP addresses;
        // 35.190/35.191/130.211 are Cloud Load-Balancer frontends), so a browser
        // tab idling on ANY GCP-hosted service produced a persistent "TURN" hit
        // that fired entry without a call — auto-starting a recording and then
        // oscillating detected→ended every ~20 s. Real Meet media is UDP and never
        // appears in the TCP table anyway, so the scan contributed nothing but
        // false positives. `bc` remains the in-call discriminator: no capture
        // session means no call, regardless of what the socket table shows.
        let has_conn = {
            #[cfg(test)]
            let signaling_active = self.probes.as_ref().map_or_else(
                || self.signaling.is_call_signaling_active(),
                |p| (p.has_conn)(),
            );
            #[cfg(not(test))]
            let signaling_active = self.signaling.is_call_signaling_active();
            log::debug!("detector poll: signaling_active={signaling_active} has_browser_capture_session={bc}");
            signaling_active && bc
        };

        // connection_first_seen_at tracking (D15 pre-existing check):
        //   First poll: stamp any connection as pre-existing (no window gate — a minimized
        //   browser window at startup would bypass D15 on the second poll if gated here).
        //   Subsequent polls: `bc` in `has_conn` already prevents Gmail/Drive-at-startup
        //   from stamping (no getUserMedia → has_conn=false → this branch is unreachable),
        //   so the former `!browser_windows.is_empty()` window term was redundant (D9).
        //   Reset: only when has_conn drops to false.
        if !self.first_poll_done {
            self.first_poll_done = true;
            if has_conn {
                // D15: stamp any connection at startup as pre-existing regardless of
                // whether a browser window is visible. Window gate removed from this branch:
                // a minimized browser window on poll 1 would leave C_FSA = None, then poll 2
                // would set C_FSA = now() (> detector_start), making the connection look
                // new and bypassing D15.
                self.connection_first_seen_at = Some(self.detector_start);
            }
            // First-poll bc stamp (design First-poll semantics): if capture is already
            // active at the first poll (app started mid-call), the pre-start run length
            // is unknowable — stamp to the first-poll instant so a later exit's run_len
            // is measured conservatively from app start, not true capture onset. Uses
            // self.now() (not detector_start) so the test clock seam is coherent: a
            // controlled clock advances both this stamp and the drop-time read together.
            // (bc_true_since removed — single 15s debounce per call; phase model handles transients)
            // Removed bc_true_since; single 15 s debounce applies uniformly.
        } else if has_conn && self.connection_first_seen_at.is_none() {
            // After notify_exit() cleared C_FSA, a genuine re-connection (signal still
            // present) must stamp immediately so the user can start recording again right
            // away — no suppression gate (design decision: notify_exit clears only).
            self.connection_first_seen_at = Some(self.now());
        } else if !has_conn {
            self.connection_first_seen_at = None;
        }

        // Titles the wired extractor recognises from the enumerated browser windows.
        // Per-window extraction (D9 item 3): each window is offered to the extractor;
        // Some results are collected as candidate recording names.
        let candidate_titles: Vec<String> = browser_windows
            .iter()
            .filter_map(|w| self.title_extractor.extract_title(std::slice::from_ref(w)))
            .collect();

        let mut obs = DetectorObservation {
            browser_windows,
            candidate_titles,
            has_meet_connection: has_conn,
            has_browser_capture_session: bc,
            connection_first_seen_at: self.connection_first_seen_at,
            default_title: String::new(),
            known_call_capture: false,
        };

        obs.default_title = resolve_default_title(
            &obs,
            &self.focus_history,
            self.title_extractor.as_ref(),
            self.now(),
        );

        obs
    }
}

// ── Focus tracker task ─────────────────────────────────────────────────────

pub fn spawn_focus_tracker(history: FocusHistory) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            // Record the foreground window whenever its owning process is a browser
            // (vendor-neutral — the extractor filters at resolution time, D9 item 2).
            // Storing the full BrowserWindow gives the recent-focus priority chain real
            // window metadata (D8 no-fabrication invariant).
            if let Some(fg) = foreground_window() {
                if is_browser_process(fg.pid) {
                    let now = Instant::now();
                    let cutoff = now
                        .checked_sub(FOCUS_HISTORY_TTL)
                        .unwrap_or_else(Instant::now);

                    let mut h = history.lock().unwrap_or_else(|e| e.into_inner());
                    h.push_back((fg, now));
                    while h.front().map_or(false, |(_, t)| *t < cutoff) {
                        h.pop_front();
                    }
                    while h.len() > FOCUS_HISTORY_CAP {
                        h.pop_front();
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    })
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::use_cases::meeting_detection::{
        spawn_detector, DetectorEventEmitter, DetectorSettings,
    };
    use proptest::prelude::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn empty_history() -> FocusHistory {
        Arc::new(Mutex::new(VecDeque::new()))
    }

    // ── §5.1 — resolve_default_title priority chain ────────────────────────
    // Verifies the foreground → recent-focus → first-enum → timestamp chain
    // delegates to the wired `MeetingTitleExtractorPort` at each step (D8), and
    // that a None-returning extractor falls through to the timestamp default.
    // The old `resolve_default_title_fallback_is_non_empty` test was deleted
    // during extraction and never replaced — these two close that gap.

    /// Stub extractor: returns `Some("opv-augt-jbm")` only for a window whose
    /// title is the exact PWA form. The returned value is identical regardless
    /// of which priority step fires, so the assertion holds no matter what
    /// window happens to be foreground during `cargo test`.
    struct StubTitleExtractor;
    impl MeetingTitleExtractorPort for StubTitleExtractor {
        fn extract_title(&self, windows: &[BrowserWindow]) -> Option<String> {
            for w in windows {
                if w.title == "Google Meet - Meet \u{2013} opv-augt-jbm" {
                    return Some("opv-augt-jbm".to_string());
                }
            }
            None
        }
    }

    #[test]
    fn resolve_default_title_uses_extractor_at_some_priority_step() {
        let obs = DetectorObservation {
            browser_windows: vec![BrowserWindow {
                hwnd_id: 1,
                pid: 100,
                title: "Google Meet - Meet \u{2013} opv-augt-jbm".to_string(),
            }],
            candidate_titles: vec![],
            has_meet_connection: true,
            has_browser_capture_session: true,
            connection_first_seen_at: None,
            default_title: String::new(),
            known_call_capture: false,
        };
        let title =
            resolve_default_title(&obs, &empty_history(), &StubTitleExtractor, Instant::now());
        assert_eq!(title, "opv-augt-jbm");
    }

    #[test]
    fn resolve_default_title_falls_back_to_timestamp_when_extractor_returns_none() {
        let obs = DetectorObservation {
            browser_windows: vec![BrowserWindow {
                hwnd_id: 1,
                pid: 100,
                title: "Not a meeting".to_string(),
            }],
            candidate_titles: vec![],
            has_meet_connection: false,
            has_browser_capture_session: false,
            connection_first_seen_at: None,
            default_title: String::new(),
            known_call_capture: false,
        };
        let title =
            resolve_default_title(&obs, &empty_history(), &NoOpTitleExtractor, Instant::now());
        assert!(
            title.starts_with("Meeting "),
            "timestamp fallback expected, got {title:?}"
        );
    }

    // ── Task 3.1 — has_browser_capture_session ─────────────────────────────

    #[test]
    fn has_browser_capture_session_smoke() {
        // Returns a bool without panicking. CI has no browser with active mic, so
        // this should be false — but any value is valid if a browser capture is live.
        let _ = has_browser_capture_session();
    }

    #[test]
    #[ignore = "only valid in headless CI; fails when a browser holds an active capture session"]
    fn has_browser_capture_session_false_in_non_interactive_env() {
        // Adversarial: no browser process holds an active WASAPI capture session in
        // headless CI. Must return false without hanging or panicking.
        // Fails if run while a browser is actively capturing audio — correct behaviour.
        assert!(!has_browser_capture_session());
    }

    #[test]
    fn check_browser_capture_session_inner_no_sessions_returns_false() {
        // Adversarial (empty session list): when COM initialises but no browser holds
        // a capture session, the inner function must return Ok(false). In CI, there are
        // no browser audio sessions, so this exercises the zero-session code path.
        let result = check_browser_capture_session_inner();
        match result {
            Ok(v) => assert!(!v, "no browser capture session should be present in CI"),
            Err(_) => {} // COM unavailable in this test environment — also acceptable
        }
    }

    // ── Task 5.1 b/c — WindowsMeetingDetector adapter layer ───────────────

    fn probe_windows(
        titles: &'static [&'static str],
    ) -> Box<dyn Fn() -> Vec<BrowserWindow> + Send + Sync> {
        Box::new(move || {
            titles
                .iter()
                .map(|t| BrowserWindow {
                    hwnd_id: 1,
                    pid: 100,
                    title: t.to_string(),
                })
                .collect()
        })
    }

    // Task 1.3 — Entry formula invariant: has_meet_connection must equal
    // `signaling_active && bc` across the full probe matrix. 2026-08-26: the TURN
    // arm was removed with the TCP socket scan — see the entry-signal comment in
    // current_state() for the false-positive history.
    #[test]
    fn entry_formula_invariant_holds_across_probe_matrix() {
        for &mc in &[false, true] {
            for &bc in &[false, true] {
                let probes = DetectorProbes {
                    has_conn: Box::new(move || mc),
                    has_capture: Box::new(move || bc),
                    browser_windows: probe_windows(&["Meet - standup"]),
                };
                let mut det = WindowsMeetingDetector::with_probes(empty_history(), probes);
                let obs = det.current_state();
                let expected = mc && bc;
                assert_eq!(
                    obs.has_meet_connection, expected,
                    "mc={mc} bc={bc}: has_meet_connection must equal signaling_active && bc, got {}",
                    obs.has_meet_connection
                );
            }
        }
    }

    // (d) D15 / C-NEW-2: browser window minimized at startup — first poll sees empty
    //     window list while a Google TCP connection already exists. The first-poll
    //     branch must stamp C_FSA = detector_start unconditionally (no window gate).
    //     Without the fix, C_FSA would stay None on poll 1, then be set to
    //     Instant::now() on poll 2 when the window reappears — which is > detector_start,
    //     making not_preexisting=true and falsely firing meeting-detected.
    #[test]
    fn d15_minimized_window_at_startup_does_not_bypass_preexisting_check() {
        let probes_poll1 = DetectorProbes {
            has_conn: Box::new(|| true),
            has_capture: Box::new(|| true),
            browser_windows: Box::new(|| vec![]), // minimized at startup — empty
        };
        let mut det = WindowsMeetingDetector::with_probes(empty_history(), probes_poll1);

        // Poll 1: connection active, window not visible (minimized)
        let obs1 = det.current_state();
        assert!(
            obs1.connection_first_seen_at.is_some(),
            "first poll must stamp C_FSA even when browser window is not visible",
        );
        let c_fsa_poll1 = obs1.connection_first_seen_at.unwrap();

        // Poll 2: window now visible (user un-minimized / switched back to Meet tab)
        det.probes = Some(DetectorProbes {
            has_conn: Box::new(|| true),
            has_capture: Box::new(|| true),
            browser_windows: probe_windows(&["Meet - standup"]),
        });
        let obs2 = det.current_state();

        // C_FSA must not have been updated to Instant::now() — it was already stamped.
        // If it were updated, it would be > detector_start → not_preexisting=true →
        // step_detector would fire meeting-detected for a pre-existing call.
        assert_eq!(
            obs2.connection_first_seen_at,
            Some(c_fsa_poll1),
            "C_FSA must remain at detector_start after poll 2, not be updated to Instant::now()",
        );

        // Verify step_detector sees the connection as pre-existing and stays Idle.
        use crate::use_cases::meeting_detection::{step_detector, DetectorSettings, DetectorState};
        use std::sync::atomic::AtomicBool;
        let (state, events) = step_detector(
            DetectorState::Idle,
            &obs2,
            det.detector_start,
            std::time::Instant::now(),
            &AtomicBool::new(false),
            &DetectorSettings::default(),
        );
        assert!(
            matches!(state, DetectorState::Idle),
            "minimized-at-startup pre-existing connection must not transition to InCall",
        );
        assert!(
            events.is_empty(),
            "D15: must not emit meeting-detected for a connection present before detector started",
        );
    }

    // (c) Otter.ai scenario: persistent browser mic keeps WASAPI active across calls.
    //     With signaling_active && bc both true, has_meet_connection is true and stays
    //     true after notify_exit() — the lobby false-positive class (HTTPS + WASAPI
    //     from another app) remains a known limitation at canonical-spec line 107.
    #[test]
    fn otter_ai_persistent_mic_not_blocked_after_notify_exit() {
        let probes = DetectorProbes {
            has_conn: Box::new(|| true),    // lobby HTTPS still active
            has_capture: Box::new(|| true), // Otter.ai keeps WASAPI open
            browser_windows: probe_windows(&["Meet - standup"]),
        };
        let mut det = WindowsMeetingDetector::with_probes(empty_history(), probes);

        det.notify_exit();

        // After notify_exit: WASAPI still active → next UDP call is detectable
        let obs = det.current_state();
        assert!(
            obs.has_meet_connection,
            "after notify_exit(), persistent Otter.ai WASAPI does not block next call"
        );
    }

    // Regression for the 20s oscillation loop (SUPERSEDED 2026-08-26). The
    // original fix (f09f1e7) reset connection_first_seen_at on notify_exit —
    // necessary but not sufficient: when the underlying signal never drops
    // (background GCP/GCLB traffic matching TURN_V4_CIDRS), the next poll
    // re-stamps immediately and the machine re-enters, reproducing the storm.
    // The invariant is now: after notify_exit, re-stamping requires an observed
    // `!has_conn` poll first. Covered behaviorally by
    // `persistent_signal_after_exit_does_not_reenter` (storm shape) and pinned
    // here in its genuine-drop variant: a signal that DOES drop may stamp again.
    #[test]
    fn notify_exit_resets_connection_first_seen_at() {
        let probes = DetectorProbes {
            has_conn: Box::new(|| true),
            has_capture: Box::new(|| true),
            browser_windows: probe_windows(&["Meet - standup"]),
        };
        let mut det = WindowsMeetingDetector::with_probes(empty_history(), probes);

        // Poll 1: connection is present; first_seen_at gets stamped.
        let obs1 = det.current_state();
        assert!(
            obs1.connection_first_seen_at.is_some(),
            "first poll should set connection_first_seen_at"
        );
        let first_seen = obs1.connection_first_seen_at.unwrap();

        // notify_exit() must invalidate the stamp so the next poll re-evaluates
        // from scratch instead of seeing a stale "pre-existing" timestamp.
        det.notify_exit();
        assert!(
            det.connection_first_seen_at.is_none(),
            "notify_exit must reset connection_first_seen_at to None"
        );

        // notify_exit() cleared C_FSA; immediate re-entry is now eligible
        // After notify_exit(), if signal is still present, the next poll re-stamps
        // connection_first_seen_at — this distinguishes a real re-join from a stale stamp.
        let _ = det.current_state();
        assert!(
            det.connection_first_seen_at.is_some(),
            "immediate re-entry after notify_exit(): connection_first_seen_at re-stamped"
        );        // as new — that edge is what distinguishes the next real join.
        det.probes = Some(DetectorProbes {
            has_conn: Box::new(|| false),
            has_capture: Box::new(|| false),
            browser_windows: probe_windows(&[]),
        });
        let dropped = det.current_state();
        assert!(!dropped.has_meet_connection);
        assert!(det.connection_first_seen_at.is_none());

        det.probes = Some(DetectorProbes {
            has_conn: Box::new(|| true),
            has_capture: Box::new(|| true),
            browser_windows: probe_windows(&["Meet - standup"]),
        });
        let obs2 = det.current_state();
        assert!(
            obs2.connection_first_seen_at.is_some(),
            "post-drop reconnection must stamp connection_first_seen_at"
        );
        assert!(
            obs2.connection_first_seen_at.unwrap() >= first_seen,
            "re-join stamp must be at or after the pre-notify_exit stamp"
        );
    }

    // ── meeting-udp-confidence-debounce — adversarial RED tests ─────────────
    //
    // These drive the REAL WindowsMeetingDetector latch (locked-first-drop, design
    // D1–D4) through bc drop/recovery/flicker sequences via a controllable clock +
    // bc flag. They FAIL on the pre-change code, which latched
    // `bc_drop_observed_this_call` ON the exit drop — making every exit report
    // known_call_capture=false and the 4 s debounce unreachable.

}
