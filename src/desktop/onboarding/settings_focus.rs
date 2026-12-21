//! Bringing the tour back after System Settings: whether an asked permission
//! stayed untrusted once the person returned ([`StalePermissionTracker`]),
//! and returning Hex to the front after a grant ([`ReturnFromSettings`]).

/// How long after returning from System Settings an asked permission must stay
/// untrusted before Hex offers `"Still grey? Fix it"`.
const STALE_RETURN_DELAY: std::time::Duration = std::time::Duration::from_secs(2);
/// Fallback when System Settings stayed side-by-side without taking focus (such
/// as under a tiling window manager) while Hex remained active and untrusted.
pub const STALE_SIDE_BY_SIDE_DELAY: std::time::Duration = std::time::Duration::from_secs(6);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SettingsFocus {
    pub settings_open: bool,
    pub settings_frontmost: bool,
    pub hex_active: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum PermissionAsk {
    #[default]
    Idle,
    /// Asked at `at`; System Settings has not taken focus yet.
    Asked { at: std::time::Instant },
    /// System Settings was seen active (or open while Hex was inactive);
    /// `returned_at` tracks the return grace window once focus leaves Settings.
    SeenSettings {
        returned_at: Option<std::time::Instant>,
    },
    /// Remained untrusted past the grace window.
    Stale,
}

/// Tracks one asked permission across System Settings focus changes so Hex
/// offers `"Still grey? Fix it"` only after the person went to System Settings,
/// came back (or closed it), and Hex is still untrusted.
#[derive(Clone, Copy, Debug, Default)]
pub struct StalePermissionTracker {
    state: PermissionAsk,
}

impl StalePermissionTracker {
    pub fn note_asked(&mut self, now: std::time::Instant) {
        self.state = PermissionAsk::Asked { at: now };
    }

    pub fn clear(&mut self) {
        self.state = PermissionAsk::Idle;
    }

    pub const fn is_waiting(&self) -> bool {
        !matches!(self.state, PermissionAsk::Idle)
    }

    pub fn poll(&mut self, now: std::time::Instant, untrusted: bool, focus: SettingsFocus) -> bool {
        if !untrusted {
            self.clear();
            return false;
        }
        // While System Settings' window is open and Hex is inactive (including
        // during Touch ID / password sheets or dragging from Finder), the
        // person has not returned to Hex yet.
        let away_in_settings =
            focus.settings_open && (focus.settings_frontmost || !focus.hex_active);
        match self.state {
            PermissionAsk::Idle => false,
            PermissionAsk::Stale => true,
            PermissionAsk::Asked { at } => {
                if away_in_settings {
                    self.state = PermissionAsk::SeenSettings { returned_at: None };
                    false
                } else if focus.hex_active
                    && now.saturating_duration_since(at) >= STALE_SIDE_BY_SIDE_DELAY
                {
                    self.state = PermissionAsk::Stale;
                    true
                } else {
                    false
                }
            }
            PermissionAsk::SeenSettings { returned_at } => {
                if away_in_settings {
                    self.state = PermissionAsk::SeenSettings { returned_at: None };
                    false
                } else {
                    let returned_at = returned_at.unwrap_or(now);
                    if now.saturating_duration_since(returned_at) >= STALE_RETURN_DELAY {
                        self.state = PermissionAsk::Stale;
                        true
                    } else {
                        self.state = PermissionAsk::SeenSettings {
                            returned_at: Some(returned_at),
                        };
                        false
                    }
                }
            }
        }
    }
}

/// How long after a grant System Settings may take to come back to the
/// front (an authentication sheet closing) before Hex stops waiting to
/// return.
const RETURN_FROM_SETTINGS_WINDOW: std::time::Duration = std::time::Duration::from_secs(3);

/// Brings Hex back after the person grants an asked permission in System
/// Settings, so the tour is in front again. Hex returns only while System
/// Settings is still the frontmost app: someone who moved on to another app
/// keeps it.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReturnFromSettings {
    granted_at: Option<std::time::Instant>,
}

impl ReturnFromSettings {
    pub fn note_granted(&mut self, now: std::time::Instant) {
        self.granted_at = Some(now);
    }

    pub const fn is_pending(&self) -> bool {
        self.granted_at.is_some()
    }

    /// Whether to bring Hex forward now.
    pub fn poll(&mut self, now: std::time::Instant, focus: SettingsFocus) -> bool {
        let Some(granted_at) = self.granted_at else {
            return false;
        };
        if focus.hex_active
            || now.saturating_duration_since(granted_at) > RETURN_FROM_SETTINGS_WINDOW
        {
            self.granted_at = None;
            return false;
        }
        if focus.settings_frontmost {
            self.granted_at = None;
            return true;
        }
        false
    }
}
