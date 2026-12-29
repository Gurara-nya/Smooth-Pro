//! Inspect capabilities without prompting. Start permission requests only on explicit UI actions.
use crate::jobs::{Link, Msg};
use smooth_platform::util;
use windows::core::h;
use windows::Devices::WiFi::{WiFiAccessStatus, WiFiAdapter};
use windows::Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus as Cap};
use windows::Win32::System::WinRT::*;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus as Listener};

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Unknown,
    Prompt,
    Allowed,
    Denied,
    Asking,
}
pub fn wifi() -> Status {
    match AppCapability::Create(h!("wiFiControl")).and_then(|c| c.CheckAccess()) {
        Ok(Cap::Allowed) => Status::Allowed,
        Ok(Cap::UserPromptRequired) => Status::Prompt,
        Ok(Cap::DeniedByUser | Cap::DeniedBySystem) => Status::Denied,
        _ => Status::Unknown,
    }
}
pub fn notifications() -> Status {
    match UserNotificationListener::Current().and_then(|l| l.GetAccessStatus()) {
        Ok(Listener::Allowed) => Status::Allowed,
        Ok(Listener::Denied) => Status::Denied,
        Ok(_) => Status::Prompt,
        Err(_) => Status::Unknown,
    }
}
pub fn delivery_off() -> bool {
    util::reg_u32(windows::Win32::System::Registry::HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\PushNotifications", "ToastEnabled") == Some(0)
}

pub fn report() {
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    println!("WiFi: {:?}, notifications: {:?}, system delivery off: {}", wifi(), notifications(), delivery_off());
}
pub fn request(link: Link, network: bool) {
    // Start on the UI thread. Wait away from the dispatcher so Windows can show its dialog.
    if network {
        let op = WiFiAdapter::RequestAccessAsync();
        util::thread("wifi-consent", move || {
            let allowed = op.and_then(|r| r.join()).is_ok_and(|s| s == WiFiAccessStatus::Allowed);
            link.send(Msg::Consent(true, allowed));
        });
    } else {
        let op = UserNotificationListener::Current().and_then(|l| l.RequestAccessAsync());
        util::thread("notification-consent", move || {
            let allowed = op.and_then(|r| r.join()).is_ok_and(|s| s == Listener::Allowed);
            link.send(Msg::Consent(false, allowed));
        });
    }
}
