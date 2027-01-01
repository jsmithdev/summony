/// The main area's view: the apps search (first), then Bluetooth, Wi-Fi,
/// Media, Audio, and Notifications, cycling with wraparound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum View {
    Apps,
    Bluetooth,
    Wifi,
    Media,
    Audio,
    Notif,
}

impl View {
    pub(super) fn from_show_target(target: Option<crate::ipc::protocol::ShowTarget>) -> Self {
        match target {
            Some(crate::ipc::protocol::ShowTarget::View { name }) => match name {
                crate::ipc::protocol::ShowView::Apps => Self::Apps,
                crate::ipc::protocol::ShowView::Bluetooth => Self::Bluetooth,
                crate::ipc::protocol::ShowView::Wifi => Self::Wifi,
                crate::ipc::protocol::ShowView::Media => Self::Media,
                crate::ipc::protocol::ShowView::Audio => Self::Audio,
                crate::ipc::protocol::ShowView::Notif => Self::Notif,
            },
            _ => Self::Apps,
        }
    }

    pub(super) fn step(self, delta: i32) -> Self {
        match (self, delta.signum()) {
            (view, 0) => view,
            (Self::Apps, 1) => Self::Bluetooth,
            (Self::Bluetooth, 1) => Self::Wifi,
            (Self::Wifi, 1) => Self::Media,
            (Self::Media, 1) => Self::Audio,
            (Self::Audio, 1) => Self::Notif,
            (Self::Notif, 1) => Self::Apps,
            (Self::Apps, -1) => Self::Notif,
            (Self::Notif, -1) => Self::Audio,
            (Self::Bluetooth, -1) => Self::Apps,
            (Self::Wifi, -1) => Self::Bluetooth,
            (Self::Media, -1) => Self::Wifi,
            (Self::Audio, -1) => Self::Media,
            _ => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::View;

    #[test]
    fn direct_show_target_maps_to_named_views() {
        use crate::ipc::protocol::{ShowTarget, ShowView};
        assert_eq!(
            View::from_show_target(Some(ShowTarget::View {
                name: ShowView::Bluetooth
            })),
            View::Bluetooth
        );
        assert_eq!(
            View::from_show_target(Some(ShowTarget::View {
                name: ShowView::Wifi
            })),
            View::Wifi
        );
        assert_eq!(
            View::from_show_target(Some(ShowTarget::View {
                name: ShowView::Media
            })),
            View::Media
        );
        assert_eq!(
            View::from_show_target(Some(ShowTarget::View {
                name: ShowView::Audio
            })),
            View::Audio
        );
        assert_eq!(
            View::from_show_target(Some(ShowTarget::View {
                name: ShowView::Notif
            })),
            View::Notif
        );
        assert_eq!(
            View::from_show_target(Some(ShowTarget::Prefix { prefix: ':' })),
            View::Apps
        );
    }

    #[test]
    fn view_navigation_wraps_in_both_directions() {
        assert_eq!(View::Apps.step(1), View::Bluetooth);
        assert_eq!(View::Bluetooth.step(1), View::Wifi);
        assert_eq!(View::Wifi.step(1), View::Media);
        assert_eq!(View::Media.step(1), View::Audio);
        assert_eq!(View::Audio.step(1), View::Notif);
        assert_eq!(View::Notif.step(1), View::Apps);
        assert_eq!(View::Apps.step(-1), View::Notif);
        assert_eq!(View::Notif.step(-1), View::Audio);
        assert_eq!(View::Audio.step(-1), View::Media);
        assert_eq!(View::Media.step(-1), View::Wifi);
        assert_eq!(View::Wifi.step(-1), View::Bluetooth);
        assert_eq!(View::Bluetooth.step(-1), View::Apps);
    }
}
