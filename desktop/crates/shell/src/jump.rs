//! Switch to a desktop app on an explicit click. Only a client enum crosses
//! this boundary. Neither the target nor arguments come from a session.
use crate::app::App;
use crate::jobs::Msg;
use smooth_core::activity::Client;
use smooth_platform::{apps, util, wins};

pub(crate) fn registered(client: Client, id: &str) -> bool {
    let wanted = match client {
        Client::Codex => "OpenAI.Codex_2p2nqsd0c76g0!App",
        Client::Claude => "Claude_pzs8sxrjxfjjc!Claude",
        Client::Antigravity => "electron.app.Antigravity",
    };
    id.eq_ignore_ascii_case(wanted)
}

pub(crate) fn belongs(w: &wins::Win, client: Client) -> bool {
    if registered(client, &w.aumid) {
        return true;
    }
    let file = w.exe.rsplit('\\').next().unwrap_or("");
    match client {
        Client::Codex => file.eq_ignore_ascii_case("codex.exe") || file.eq_ignore_ascii_case("chatgpt.exe") && w.exe.contains("OpenAI.Codex_"),
        Client::Claude => file.eq_ignore_ascii_case("claude.exe"),
        Client::Antigravity => file.eq_ignore_ascii_case("Antigravity.exe"),
    }
}

pub fn fallback() -> &'static str {
    crate::shelf::lang("无法切换到客户端，请确认桌面应用已安装。", "Could not switch to the desktop app. Check that it is installed.")
}

pub fn open(app: &mut App, client: Client) {
    if app.run.hands_off {
        return;
    }
    // Shell lists run front to back. Don't toggle or minimize an active app.
    let win = app
        .st
        .wins
        .iter()
        .find(|w| (belongs(w, client) || app.st.owner.get(&w.hwnd).is_some_and(|id| registered(client, id))) && wins::exists(w.hwnd) && wins::pid(util::hwnd(w.hwnd)) == w.pid)
        .map(|w| w.hwnd);
    if let Some(h) = win {
        app.close(false);
        wins::activate(h);
        return;
    }
    // Use an installed Windows app with no parameters, never a CLI command.
    let Some(id) = app.st.apps.iter().find(|a| registered(client, &a.id)).map(|a| a.id.clone()) else {
        app.say(client.label(), fallback());
        return;
    };
    app.close(false);
    let link = app.link.clone();
    util::thread("show-client", move || {
        if !apps::launch(&id, false) {
            link.send(Msg::WorkFallback(client));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_apps_by_identity_and_never_by_document_title() {
        let mut w = wins::Win { hwnd: 1, title: "Claude Code, Codex, Antigravity".into(), aumid: String::new(), exe: r"C:\Windows\notepad.exe".into(), pid: 12, minimized: false, monitor: 0 };
        assert!(Client::ALL.iter().all(|c| !belongs(&w, *c)));
        w.exe = r"C:\Programs\antigravity\Antigravity.exe".into();
        assert!(belongs(&w, Client::Antigravity));
        assert!(!belongs(&w, Client::Claude));
        w.exe.clear();
        w.aumid = "OpenAI.Codex_2p2nqsd0c76g0!App".into();
        assert!(belongs(&w, Client::Codex));
        assert!(!registered(Client::Codex, "OpenAI.Codex_2p2nqsd0c76g0!App?extra"));
        assert!(registered(Client::Claude, "Claude_pzs8sxrjxfjjc!Claude"));
        assert!(registered(Client::Antigravity, "electron.app.Antigravity"));
    }
    #[test]
    #[ignore = "Read-only window matching, never changes focus"]
    fn running_clients() {
        let windows = wins::Lister::default().list();
        for client in Client::ALL {
            eprintln!("{} windows {}", client.label(), windows.iter().filter(|w| belongs(w, client)).count());
        }
    }
}
