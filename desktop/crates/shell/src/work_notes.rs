//! Ephemeral, independent delivery for AI clients: what they say themselves, and what is over.
//! No conversation lookup, disk history, command parsing or activation links.
use smooth_core::activity::{Client, Finish};
use smooth_platform::notify::Note;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Never infer a sender from the notification title or its contents.
pub fn sender(n: &Note) -> Option<Client> {
    let id = n.aumid.trim();
    if let Some(c) = Client::ALL.into_iter().find(|c| crate::jump::registered(*c, id)) {
        return Some(c);
    }
    let value = if id.is_empty() { n.app.trim() } else { id };
    let leaf = value.rsplit(['\\', '/']).next().unwrap_or_default().to_ascii_lowercase();
    match leaf.as_str() {
        "codex.exe" | "chatgpt.exe" | "openai.codex" | "openai.chatgpt" | "codex" | "chatgpt" => Some(Client::Codex),
        "claude.exe" | "claude" | "claude code" | "com.anthropic.claudefordesktop" => Some(Client::Claude),
        "antigravity.exe" | "antigravity" | "antigravity ide" | "antigravity ide.exe" | "electron.app.antigravity ide" => Some(Client::Antigravity),
        _ => None,
    }
}

/// A task that is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Done {
    pub root: u64,
    pub seconds: u64,
    pub good: bool,
}
#[derive(Clone, Debug)]
pub struct Message {
    pub key: u64,
    pub client: Client,
    pub title: String,
    pub body: String,
    pub done: Option<Done>,
    /// These are our words, not those of the client.
    own: bool,
    id: u32,
    sender: String,
    received: Instant,
}
#[derive(Default)]
pub struct Inbox {
    pub items: VecDeque<Message>,
    pub history: bool,
    next: u64,
    queue: VecDeque<u64>,
    showing: Option<(u64, Instant)>,
    /// How long one of them is shown.
    time: Duration,
}
/// A client that says itself that it is done does so within this time, sooner or later than we know it.
const NEAR: Duration = Duration::from_secs(4);
/// There is little to read when nobody but us says something.
const BRIEF: Duration = Duration::from_millis(4600);
fn line(s: &str) -> String {
    let clean = s.chars().take(1024).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    smooth_core::activity::short(&clean, 240)
}
impl Inbox {
    pub fn current(&self) -> Option<&Message> {
        let k = self.showing?.0;
        self.items.iter().find(|m| m.key == k)
    }
    pub fn until(&self) -> Option<Instant> {
        self.showing.map(|v| v.1)
    }
    pub fn receive(&mut self, client: Client, n: &Note, now: Instant, popup: bool) {
        let (title, body) = (line(&n.title), line(&n.body));
        if title.is_empty() && body.is_empty() {
            return;
        }
        // A tray balloon may arrive again as an ordinary Windows toast.
        if let Some(old) = self.items.iter_mut().find(|m| m.client == client && m.title == title && m.body == body && now.saturating_duration_since(m.received) < Duration::from_secs(4)) {
            if old.id == 0 && n.id != 0 {
                old.id = n.id;
                old.sender.clone_from(&n.aumid);
            }
            return;
        }
        if n.id != 0 {
            self.items.retain(|m| m.id != n.id);
        }
        self.put(Message { key: 0, client, title, body, done: None, own: false, id: n.id, sender: n.aumid.clone(), received: now }, popup);
    }
    fn put(&mut self, m: Message, popup: bool) {
        self.next = self.next.wrapping_add(1);
        self.items.push_front(Message { key: self.next, ..m });
        self.items.truncate(24);
        if popup {
            if self.queue.len() >= 5 {
                self.queue.pop_front();
            }
            self.queue.push_back(self.next);
        }
    }
    /// A task is over. When its client has just said so itself, that card gets the seal. `alone`: no other
    /// task of this client waits for an answer, which it might have been about.
    pub fn finish(&mut self, f: &Finish, (title, body): (String, String), alone: bool, now: Instant, popup: bool) {
        let done = Some(Done { root: f.root, seconds: f.seconds, good: f.good });
        let near = |m: &&mut Message| alone && m.client == f.client && m.done.is_none() && now.saturating_duration_since(m.received) < NEAR;
        if let Some(m) = self.items.iter_mut().find(near) {
            m.done = done;
            let key = m.key;
            self.stay(key, now);
        } else {
            self.put(Message { key: 0, client: f.client, title, body, done, own: true, id: 0, sender: String::new(), received: now }, popup);
        }
    }
    /// What a client says about a task that has just ended belongs on the card there is for that.
    pub fn tell(&mut self, client: Client, n: &Note, now: Instant) -> bool {
        let (title, body) = (line(&n.title), line(&n.body));
        let near = |m: &&mut Message| m.own && m.client == client && now.saturating_duration_since(m.received) < NEAR;
        let Some(m) = self.items.iter_mut().find(near).filter(|_| !title.is_empty() || !body.is_empty()) else { return false };
        (m.title, m.body, m.own, m.id, m.received) = (title, body, false, n.id, now);
        m.sender.clone_from(&n.aumid);
        let key = m.key;
        self.stay(key, now);
        true
    }
    /// There is something new on it: time to read that.
    fn stay(&mut self, key: u64, now: Instant) {
        if let Some(s) = self.showing.as_mut().filter(|s| s.0 == key) {
            s.1 = now + self.time;
        }
    }
    /// Something has begun or waits for an answer: a card about what is over is not in its way. And when it
    /// is the same conversation that goes on, nobody has to hear any more that it was done.
    pub fn give_way(&mut self, client: Client, root: u64) {
        let done = |k: u64| self.items.iter().find(|m| m.key == k).and_then(|m| Some((m.client, m.done?.root)));
        self.showing = self.showing.filter(|s| done(s.0).is_none());
        let queue = self.queue.iter().copied().filter(|k| done(*k) != Some((client, root))).collect();
        self.queue = queue;
    }
    /// A notice may be withdrawn or muted while it waits its turn.
    pub fn reconcile(&mut self, ids: Option<&[u32]>, muted: &[String]) {
        self.items.retain(|m| (m.id == 0 || ids.is_none_or(|v| v.contains(&m.id))) && !muted.contains(&m.sender));
        if self.items.is_empty() {
            self.history = false;
        }
    }
    /// `busy`: something more urgent is shown, and cards about what is over wait until that is gone.
    pub fn advance(&mut self, now: Instant, duration: Duration, quiet: bool, busy: bool) -> bool {
        let before = self.showing;
        self.time = duration;
        if quiet {
            self.queue.clear();
            self.showing = None;
        } else {
            if self.until().is_some_and(|t| t <= now) || self.current().is_none() {
                self.showing = None;
                let items = &self.items;
                self.queue.retain(|k| items.iter().any(|m| m.key == *k));
                let next = self.queue.iter().filter_map(|k| items.iter().find(|m| m.key == *k)).find(|m| !busy || m.done.is_none());
                if let Some(m) = next {
                    self.showing = Some((m.key, now + if m.own { duration.min(BRIEF) } else { duration }));
                    let key = m.key;
                    self.queue.retain(|k| *k != key);
                }
            }
        }
        before != self.showing
    }
    pub fn hide(&mut self, key: u64) {
        if self.showing.is_some_and(|v| v.0 == key) {
            self.showing = None;
        }
        self.queue.retain(|k| *k != key);
    }
    pub fn forget(&mut self, key: u64) {
        self.hide(key);
        self.items.retain(|item| item.key != key);
        if self.items.is_empty() {
            self.history = false;
        }
    }
    pub fn empty(&mut self) {
        self.queue.clear();
        self.items.clear();
        self.showing = None;
        self.history = false;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn note(id: u32, app: &str, msg: &str) -> Note {
        Note { id, app: app.into(), aumid: app.into(), title: "Codex".into(), body: msg.into(), at: 0, link: Some("ignored:".into()), face: None }
    }
    #[test]
    fn classification_uses_the_sending_client_not_text() {
        for (id, c) in [
            ("OpenAI.Codex_2p2nqsd0c76g0!App", Client::Codex),
            ("Claude_pzs8sxrjxfjjc!Claude", Client::Claude),
            ("electron.app.Antigravity", Client::Antigravity),
            (r"C:\Apps\Claude.exe", Client::Claude),
        ] {
            assert_eq!(sender(&note(4, id, "")), Some(c));
        }
        for name in ["Mail", "Chrome", "FakeCodex.exe", "Vscode", "OpenAI.Codex_2p2nqsd0c76g0!App.fake"] {
            assert_eq!(sender(&note(1, name, "Antigravity, Claude, Codex")), None);
        }
    }
    #[test]
    fn burst_order_withdrawal_quiet_and_deduplication() {
        let mut b = Inbox::default();
        let t = Instant::now();
        let d = Duration::from_secs(6);
        for id in [0, 1, 2, 3] {
            let n = note(id, "Claude", &id.max(1).to_string());
            b.receive(Client::Claude, &n, t, true);
        }
        assert_eq!(b.items.len(), 3);
        assert!(b.advance(t, d, false, false));
        assert_eq!(b.current().unwrap().id, 1);
        b.reconcile(Some(&[1, 3]), &[]);
        b.advance(t + d, d, false, false);
        assert_eq!(b.current().unwrap().id, 3);
        b.advance(t + d, d, true, false);
        assert!(b.current().is_none() && !b.advance(t + d + d, d, false, false));
        for id in 10..80 {
            b.receive(Client::Codex, &note(id, "Codex", &id.to_string()), t, true);
        }
        assert_eq!((b.items.len(), b.queue.len()), (24, 5));
        b.reconcile(None, &["Codex".to_string()]);
        b.advance(t + d + d, d, false, false);
        assert!(b.current().is_none());
    }
    #[test]
    fn what_is_over_and_what_its_client_says_about_it_share_one_card() {
        let (t, d, s) = (Instant::now(), Duration::from_secs(6), Duration::from_secs(1));
        let over = |client, root| Finish { client, root, folder: String::new(), title: String::new(), seconds: 192, good: true };
        let words = || (String::from("Done"), String::from("Smooth Pro"));
        // We know first, then the client says so.
        let mut b = Inbox::default();
        b.finish(&over(Client::Claude, 1), words(), true, t, true);
        b.advance(t, d, false, false);
        let key = b.current().unwrap().key;
        assert!(!b.tell(Client::Codex, &note(4, "Codex", "Other"), t + s));
        assert!(b.tell(Client::Claude, &note(5, "Claude", "All checks pass"), t + s));
        let m = b.current().unwrap();
        assert_eq!((m.key, m.body.as_str(), m.done.unwrap().seconds, b.items.len(), b.until()), (key, "All checks pass", 192, 1, Some(t + s + d)));
        // The client was faster.
        let mut b = Inbox::default();
        b.receive(Client::Codex, &note(6, "Codex", "Ready"), t, true);
        b.advance(t, d, false, false);
        b.finish(&over(Client::Codex, 2), words(), true, t + s, true);
        assert_eq!((b.items.len(), b.current().unwrap().body.as_str(), b.current().unwrap().done.unwrap().root), (1, "Ready", 2));
        // It may have spoken of something else: another task of it waits for an answer.
        b.finish(&over(Client::Codex, 3), words(), false, t + s, true);
        assert_eq!(b.items.len(), 2);
        // What begins comes first. The card for the same conversation is not needed any more.
        b.finish(&over(Client::Claude, 4), words(), true, t + s, true);
        b.give_way(Client::Codex, 3);
        assert!(!b.advance(t + s, d, false, true) && b.current().is_none());
        assert!(b.advance(t + s, d, false, false));
        assert_eq!((b.current().unwrap().done.unwrap().root, b.until()), (4, Some(t + s + BRIEF)));
    }
}
