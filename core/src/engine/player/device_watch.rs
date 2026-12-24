//! The fallback to the default output device while the remembered one is not listed.

/// What to do with the output device after a look at the list mpv gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceStep {
    /// The remembered device is gone: play on the default one and tell the user.
    UseAuto,
    /// The remembered device is listed again: switch back to it.
    Restore(String),
}

/// Follows a remembered output device across device lists. The setting is never changed: only
/// playback moves to the default device and back.
#[derive(Debug, Default)]
pub struct DeviceWatch {
    /// Playback runs on the default device because the remembered one is missing.
    fallback: bool,
}

impl DeviceWatch {
    /// Looks for `saved` (`None` or "auto" follow the system and are never missing) in `listed`,
    /// the names mpv lists. An empty list is a failed or transient answer and changes nothing.
    pub fn observe(&mut self, saved: Option<&str>, listed: &[String]) -> Option<DeviceStep> {
        let Some(name) = saved.filter(|name| *name != "auto") else {
            self.fallback = false;
            return None;
        };
        if listed.is_empty() {
            return None;
        }
        let present = listed.iter().any(|listed| listed == name);
        if !present && !self.fallback {
            self.fallback = true;
            Some(DeviceStep::UseAuto)
        } else if present && self.fallback {
            self.fallback = false;
            Some(DeviceStep::Restore(name.to_owned()))
        } else {
            None
        }
    }

    /// The chosen device changed: the next look starts from the device as chosen.
    pub fn reset(&mut self) {
        self.fallback = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn falls_back_once_and_restores_when_listed_again() {
        let mut watch = DeviceWatch::default();
        let saved = Some("usb");
        assert_eq!(watch.observe(saved, &list(&["usb", "auto"])), None);
        assert_eq!(
            watch.observe(saved, &list(&["auto"])),
            Some(DeviceStep::UseAuto)
        );
        assert_eq!(watch.observe(saved, &list(&["auto"])), None);
        assert_eq!(
            watch.observe(saved, &list(&["usb"])),
            Some(DeviceStep::Restore("usb".to_owned()))
        );
        assert_eq!(watch.observe(saved, &list(&["usb"])), None);
    }

    #[test]
    fn an_empty_list_never_counts_as_missing() {
        let mut watch = DeviceWatch::default();
        assert_eq!(watch.observe(Some("usb"), &[]), None);
        assert_eq!(
            watch.observe(Some("usb"), &list(&["auto"])),
            Some(DeviceStep::UseAuto)
        );
        assert_eq!(watch.observe(Some("usb"), &[]), None);
        assert_eq!(
            watch.observe(Some("usb"), &list(&["usb"])),
            Some(DeviceStep::Restore("usb".to_owned()))
        );
    }

    #[test]
    fn the_system_device_is_never_missing_and_clears_the_fallback() {
        let mut watch = DeviceWatch::default();
        assert_eq!(watch.observe(None, &list(&["usb"])), None);
        assert_eq!(watch.observe(Some("auto"), &list(&["usb"])), None);
        assert!(watch.observe(Some("usb"), &list(&["x"])).is_some());
        assert_eq!(watch.observe(None, &list(&["x"])), None);
        assert!(watch.observe(Some("usb"), &list(&["x"])).is_some());
    }

    #[test]
    fn reset_starts_again_from_the_chosen_device() {
        let mut watch = DeviceWatch::default();
        assert!(watch.observe(Some("usb"), &list(&["x"])).is_some());
        watch.reset();
        assert_eq!(watch.observe(Some("hdmi"), &list(&["x", "hdmi"])), None);
    }
}
