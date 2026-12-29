use std::sync::Arc;
use std::sync::Mutex;

/// Facade so the mic-turn quiet detection use case can emit Tauri events / OS
/// notifications without holding an AppHandle. Initialized once from lib.rs.
///
/// Consent/permission/preference gating for the OS toast is NOT done here: the
/// facade's `show_os_notification` delegates to the notification manager's
/// `show_notification`, which checks `consent_given`,
/// `system_permission_granted`, the per-type preference and DND against real
/// settings before anything reaches the OS.
pub struct NotificationFacade {
    pub emit_mic_turn_quiet: Box<dyn Fn(&str, f32, f32, u64) + Send + Sync>,
    pub emit_mic_turn_recovered: Box<dyn Fn(&str) + Send + Sync>,
    pub show_os_notification: Box<dyn Fn(&str) + Send + Sync>,
}

/// One global instance shared across the app (set from lib.rs).
pub static NOTIFICATION_MANAGER: Mutex<Option<Arc<NotificationFacade>>> = Mutex::new(None);

impl NotificationFacade {
    pub fn emit_mic_turn_quiet(&self, device_name: &str, rms_level: f32, threshold_db: f32, timestamp: u64) {
        (self.emit_mic_turn_quiet)(device_name, rms_level, threshold_db, timestamp);
    }
    pub fn emit_mic_turn_recovered(&self, device_name: &str) {
        (self.emit_mic_turn_recovered)(device_name);
    }
    pub fn show_os_notification(&self, device_name: &str) {
        (self.show_os_notification)(device_name);
    }
}

/// Static facade for notification emission — the use case calls these.
pub struct NotificationManager;

impl NotificationManager {
    /// Clone the Arc out so the global lock is NOT held while the emit closure
    /// runs — a re-entrant call into this module would otherwise deadlock.
    fn facade() -> Option<Arc<NotificationFacade>> {
        NOTIFICATION_MANAGER
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn emit_mic_turn_quiet(device_name: &str, rms_level: f32, threshold_db: f32, timestamp: u64) {
        if let Some(facade) = Self::facade() {
            facade.emit_mic_turn_quiet(device_name, rms_level, threshold_db, timestamp);
        }
    }
    pub fn emit_mic_turn_recovered(device_name: &str) {
        if let Some(facade) = Self::facade() {
            facade.emit_mic_turn_recovered(device_name);
        }
    }
    pub fn show_mic_turn_quiet_toast(device_name: &str) {
        if let Some(facade) = Self::facade() {
            facade.show_os_notification(device_name);
        }
    }
}
