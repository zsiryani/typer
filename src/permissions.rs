//! A permission snapshot; querying it must never request permission or show UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PermissionStatus {
    pub accessibility: bool,
    pub screen_recording: bool,
}
impl PermissionStatus {
    pub fn needs_attention(self) -> bool {
        !self.accessibility || !self.screen_recording
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn either_missing_permission_requires_attention() {
        for (accessibility, screen_recording, attention) in [
            (true, true, false),
            (false, true, true),
            (true, false, true),
            (false, false, true),
        ] {
            assert_eq!(
                PermissionStatus {
                    accessibility,
                    screen_recording
                }
                .needs_attention(),
                attention
            );
        }
    }
}
