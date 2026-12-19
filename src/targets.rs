//! Discovery metadata, deliberately independent of Accessibility/window inspection.
//! A candidate is NOT a verified keyboard destination. Native backends must resolve
//! it to a concrete window before previewing or injecting any input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetCandidate {
    /// A native window ID on Windows; zero for an unresolved macOS application.
    pub window: u64,
    pub pid: u32,
    pub identity: String,
    pub name: String,
}

impl TargetCandidate {
    pub fn from_application(pid: u32, identity: &str, name: Option<&str>) -> Option<Self> {
        if !allowed_application(identity) {
            return None;
        }
        Some(Self {
            window: 0,
            pid,
            identity: identity.to_owned(),
            name: name.unwrap_or(identity).to_owned(),
        })
    }
}

pub fn allowed_application(identity: &str) -> bool {
    matches!(
        identity.to_ascii_lowercase().as_str(),
        "com.microsoft.vscode"
            | "com.microsoft.vscodeinsiders"
            | "com.todesktop.230313m09beyd92"
            | "us.zoom.xos"
            | "com.microsoft.teams2"
            | "com.microsoft.teams"
            | "com.cisco.webexmeetingsapp"
            | "code.exe"
            | "code - insiders.exe"
            | "cursor.exe"
            | "zoom.exe"
            | "ms-teams.exe"
            | "teams.exe"
            | "webex.exe"
            | "ciscocollabhost.exe"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_app_is_discoverable_without_a_focused_window() {
        let candidate = TargetCandidate::from_application(
            42,
            "com.microsoft.VSCode",
            Some("Visual Studio Code"),
        )
        .unwrap();
        assert_eq!(candidate.pid, 42);
        assert_eq!(candidate.name, "Visual Studio Code");
        assert_eq!(candidate.window, 0); // Bound only by the native resolution step.
    }
    #[test]
    fn missing_display_name_does_not_hide_supported_application() {
        let candidate = TargetCandidate::from_application(42, "us.zoom.xos", None).unwrap();
        assert_eq!(candidate.name, "us.zoom.xos");
    }
    #[test]
    fn identity_matching_is_case_insensitive_on_both_platforms() {
        for identity in [
            "com.microsoft.VSCode",
            "COM.MICROSOFT.TEAMS2",
            "Code.EXE",
            "MS-Teams.exe",
            "Cursor.exe",
        ] {
            assert!(TargetCandidate::from_application(42, identity, None).is_some());
        }
    }
    #[test]
    fn unrelated_applications_are_not_eligible() {
        assert!(TargetCandidate::from_application(42, "com.apple.Safari", Some("Zoom")).is_none());
        assert!(TargetCandidate::from_application(42, "not-code.exe", None).is_none());
    }
}
