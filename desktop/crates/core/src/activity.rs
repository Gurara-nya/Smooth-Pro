//! Conversation lifecycle, not tool accounting. A child belongs to exactly one
//! root conversation. Ordinary tool completions can only resolve a pending wait.
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}
pub fn key(s: &str) -> u64 {
    if s.is_empty() {
        return 0;
    }
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish().max(1)
}
/// Normalize Windows paths and local file URIs without filesystem access.
/// Only the key and the display leaf leave the observer.
fn directory(raw: &str) -> String {
    let raw = raw.trim();
    let mut p = if raw.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("file://")) {
        let uri = raw[7..].split(['?', '#']).next().unwrap_or("");
        let bytes = uri.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                let hex = |b: u8| (b as char).to_digit(16);
                if let (Some(a), Some(b)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    out.push((16 * a + b) as u8);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        }
        let Ok(mut path) = String::from_utf8(out) else { return String::new() };
        if path.get(..10).is_some_and(|p| p.eq_ignore_ascii_case("localhost/")) {
            path.drain(..9);
        } else if !path.starts_with('/') && path.as_bytes().get(1) != Some(&b':') {
            path.insert_str(0, "//");
        }
        path
    } else {
        raw.to_owned()
    };
    if p.contains('\0') {
        return String::new();
    }
    p = p.replace('\\', "/");
    let mut src = p.as_str();
    if let Some(rest) = src.strip_prefix("//?/").or_else(|| src.strip_prefix("/??/")) {
        src = rest;
    }
    let unc = src.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("UNC/")) && src.len() != p.len();
    if unc {
        src = &src[4..]
    }
    let trim = src.trim_start_matches('/');
    let drive = trim.as_bytes().get(1) == Some(&b':');
    let network = unc || !drive && src.starts_with("//");
    let prefix = if network {
        "//"
    } else if !drive && src.starts_with('/') {
        "/"
    } else {
        ""
    };
    let base = if network { 2 } else { usize::from(drive) };
    let mut parts = vec![];
    for part in trim.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.len() > base && parts.last() != Some(&"..") => {
                parts.pop();
            }
            ".." if base != 0 || !prefix.is_empty() => {}
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        return String::new();
    }
    format!("{prefix}{}", parts.join("/"))
}

pub fn short(s: &str, n: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).take(n).collect()
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Client {
    Codex,
    Claude,
    Antigravity,
}
impl Client {
    pub const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::Antigravity];
    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Antigravity => "Antigravity",
        }
    }
    pub fn bit(self) -> usize {
        1 << (self as usize)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Running,
    Approval,
    Input,
    Background,
    Done,
    Failed,
    Interrupted,
    Unknown,
}
impl Phase {
    pub fn waiting(self) -> bool {
        matches!(self, Self::Approval | Self::Input)
    }
    pub fn live(self) -> bool {
        matches!(self, Self::Running | Self::Background | Self::Approval | Self::Input)
    }
    pub fn terminal(self) -> bool {
        !self.live() && self != Self::Unknown
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Begin,
    Progress,
    Approval,
    Input,
    Resume,
    Stop,
    Failed,
    Interrupted,
    Unknown,
    Background,
}
impl Kind {
    fn phase(self) -> Phase {
        match self {
            Self::Begin | Self::Progress | Self::Resume => Phase::Running,
            Self::Approval => Phase::Approval,
            Self::Input => Phase::Input,
            Self::Stop => Phase::Done,
            Self::Failed => Phase::Failed,
            Self::Interrupted => Phase::Interrupted,
            Self::Unknown => Phase::Unknown,
            Self::Background => Phase::Background,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub client: Client,
    pub root: u64,
    pub child: u64,
    pub turn: u64,
    pub kind: Kind,
    pub project: u64,
    pub folder: String,
    pub title: String,
    pub alias: String,
    pub at: u64,
    pub started: u64,
    /// Local process observation time. Never accepted from a hook.
    #[serde(skip)]
    pub verified: u64,
    pub wait_key: u64,
    pub background: Option<Vec<u64>>,
}
impl Event {
    pub fn new(client: Client, root: u64, kind: Kind, at: u64) -> Self {
        Self { client, root, kind, at, child: 0, turn: 0, verified: 0, project: 0, folder: String::new(), title: String::new(), alias: String::new(), started: 0, wait_key: 0, background: None }
    }
    pub fn project(&mut self, path: &str) {
        let p = directory(path);
        if !p.is_empty() {
            self.project = key(&p.to_lowercase());
            self.folder = short(p.rsplit('/').next().unwrap_or(""), 48);
        }
    }
    pub fn valid(&self) -> bool {
        self.root != 0
            && self.root != self.child
            && self.folder.len() <= 192
            && self.title.len() <= 320
            && self.alias.len() <= 128
            && self.background.as_ref().is_none_or(|v| v.len() <= 128)
            && [&self.folder, &self.title, &self.alias].iter().all(|s| !s.chars().any(char::is_control))
    }
    pub fn from_hook(client: Client, input: &[u8]) -> Option<Self> {
        // All fields not named here are skipped by serde, including user text, answers,
        // tool arguments, file contents, results and authorization data.
        let h: Envelope = serde_json::from_slice(input).ok()?;
        let name = h.tool_call.as_ref().map(|c| c.name.as_str()).or(h.tool_name.as_deref()).unwrap_or("");
        let kind = match h.hook_event_name.as_str() {
            "UserPromptSubmit" | "SubagentStart" => Kind::Begin,
            "PreInvocation" | "PreModelRequest" => Kind::Progress,
            "PreToolUse" if matches!(name, "AskUserQuestion" | "request_user_input" | "ask_user" | "ask_user_question") => Kind::Input,
            "PreToolUse" if name == "ExitPlanMode" => Kind::Approval,
            "Notification" if h.notification_type.as_deref() == Some("permission_prompt") => Kind::Approval,
            "Notification" if h.notification_type.as_deref() == Some("elicitation_dialog") => Kind::Input,
            "PermissionRequest" => Kind::Approval,
            "PostToolUse" | "PostToolUseFailure" | "PermissionDenied" => Kind::Resume,
            "Interrupt" => Kind::Interrupted,
            "StopFailure" => Kind::Failed,
            "Stop" if h.termination_reason.as_deref() == Some("ERROR") => Kind::Failed,
            "Stop" if h.termination_reason.as_deref() == Some("USER_CANCELED") => Kind::Interrupted,
            "Stop" if h.fully_idle == Some(false) => Kind::Background,
            "Stop" | "SubagentStop" | "SessionEnd" => Kind::Stop,
            _ => return None,
        };
        let root = h.root_conversation_id.as_deref().filter(|s| !s.is_empty()).unwrap_or(&h.session_id);
        let mut e = Self::new(client, key(root), kind, now());
        if client == Client::Antigravity {
            if root != h.session_id {
                e.child = key(&h.session_id);
            }
        } else if !matches!(h.hook_event_name.as_str(), "SessionEnd" | "Stop" | "StopFailure" | "UserPromptSubmit") {
            e.child = key(h.agent_id.as_deref().unwrap_or(""));
        }
        if matches!(h.hook_event_name.as_str(), "SubagentStart" | "SubagentStop") && e.child == 0 {
            return None;
        }
        e.turn = key(h.turn_id.as_deref().unwrap_or(""));
        e.wait_key = key(name);
        e.project(h.workspace_paths.as_ref().and_then(|v| v.first()).map(String::as_str).or(h.cwd.as_deref()).unwrap_or(""));
        e.title = short(h.session_title.as_deref().unwrap_or(""), 80);
        e.alias = short(h.agent_type.as_deref().unwrap_or(""), 32);
        if client == Client::Claude && h.hook_event_name == "Stop" {
            e.background = h.background_tasks.map(|v| v.iter().filter(|b| !b.id.is_empty()).take(128).map(|b| key(&b.id)).collect());
        }
        if client == Client::Antigravity && h.fully_idle == Some(true) && e.child == 0 {
            e.background = Some(vec![]);
        }
        e.valid().then_some(e)
    }
}
#[derive(Deserialize)]
struct Tool {
    name: String,
}
#[derive(Deserialize)]
struct TaskId {
    id: String,
}
#[derive(Deserialize)]
struct Envelope {
    #[serde(alias = "hookEventName")]
    hook_event_name: String,
    #[serde(alias = "conversationId")]
    session_id: String,
    #[serde(alias = "rootConversationId")]
    root_conversation_id: Option<String>,
    #[serde(alias = "workspacePaths")]
    workspace_paths: Option<Vec<String>>,
    #[serde(alias = "toolCall")]
    tool_call: Option<Tool>,
    #[serde(alias = "fullyIdle")]
    fully_idle: Option<bool>,
    #[serde(alias = "terminationReason")]
    termination_reason: Option<String>,
    cwd: Option<String>,
    session_title: Option<String>,
    agent_id: Option<String>,
    agent_type: Option<String>,
    turn_id: Option<String>,
    tool_name: Option<String>,
    notification_type: Option<String>,
    background_tasks: Option<Vec<TaskId>>,
}

const MAX: usize = 128;
const STALE: u64 = 15 * 60_000;
#[derive(Debug, Clone)]
pub struct Unit {
    pub id: u64,
    pub phase: Phase,
    pub alias: String,
    pub at: u64,
    pub start: u64,
    verified: u64,
    turn: u64,
    wait: u64,
}
impl Unit {
    fn new(id: u64, at: u64) -> Self {
        Self { id, phase: Phase::Unknown, alias: String::new(), at: 0, start: at, verified: 0, turn: 0, wait: 0 }
    }
    fn update(&mut self, e: &Event, metadata: bool) -> bool {
        if self.at > e.at {
            return false;
        }
        let new_turn = e.turn != 0 && self.turn != 0 && self.turn != e.turn;
        if new_turn && (e.kind.phase().terminal() || e.kind == Kind::Resume) {
            return false;
        }
        if e.kind == Kind::Resume && (!self.phase.waiting() || self.wait != 0 && e.wait_key != 0 && self.wait != e.wait_key) {
            return false;
        }
        if self.phase.terminal() && !new_turn && (e.kind == Kind::Resume || (metadata && e.started != 0 && e.started <= self.at)) {
            return false;
        }
        let before = (self.phase, self.start);
        if self.at == 0 || new_turn || (self.phase.terminal() && e.kind.phase().live()) {
            self.start = if e.started == 0 { e.at } else { e.started.min(e.at) };
        } else if e.started != 0 && e.started < self.start {
            self.start = e.started;
        }
        if e.turn != 0 {
            self.turn = e.turn;
        }
        self.at = e.at;
        self.verified = if metadata { e.verified } else { 0 };
        if !e.alias.is_empty() {
            self.alias.clone_from(&e.alias);
        }
        // An index knows a turn is open, not whether a permission was granted.
        if !(metadata && self.phase.waiting() && e.kind == Kind::Progress && !new_turn) {
            self.phase = e.kind.phase();
            self.wait = e.wait_key;
        }
        before != (self.phase, self.start)
    }
    fn expire(&mut self, now: u64) {
        if self.phase.live() && now.saturating_sub(self.at.max(self.verified)) > STALE {
            self.phase = Phase::Unknown;
        }
    }
}

#[derive(Debug)]
pub struct Conversation {
    pub client: Client,
    pub id: u64,
    pub project: u64,
    pub folder: String,
    pub title: String,
    pub main: Unit,
    pub children: Vec<Unit>,
    pub number: u32,
    pub changed: u64,
}
impl Conversation {
    pub fn phase(&self) -> Phase {
        if self.main.phase.waiting() {
            return self.main.phase;
        }
        if let Some(r) = self.children.iter().find(|v| v.phase.waiting()) {
            return r.phase;
        }
        if self.main.phase.live() {
            return self.main.phase;
        }
        if self.children.iter().any(|r| r.phase.live()) {
            return Phase::Background;
        }
        if self.children.iter().any(|r| r.phase == Phase::Unknown) {
            return Phase::Unknown;
        }
        self.main.phase
    }
    pub fn active_children(&self) -> usize {
        self.children.iter().filter(|u| u.phase.live()).count()
    }
    pub fn pending_children(&self) -> usize {
        self.children.iter().filter(|u| u.phase.waiting()).count()
    }
    pub fn elapsed(&self, time: u64) -> u64 {
        let end = if self.phase().live() { time } else { self.changed };
        end.saturating_sub(self.main.start) / 1000
    }
    fn update(&mut self, e: &Event, metadata: bool, time: u64) -> bool {
        let mut changed = false;
        if e.project != 0 && (self.project == 0 || e.child == 0 && self.project != e.project) {
            self.project = e.project;
            self.folder.clone_from(&e.folder);
            changed = true;
        }
        if e.child == 0 && self.project == e.project && metadata && !e.folder.is_empty() && self.folder != e.folder {
            self.folder.clone_from(&e.folder);
            changed = true;
        }
        if !e.title.is_empty() && self.title != e.title && (e.child == 0 || self.title.is_empty()) {
            self.title.clone_from(&e.title);
            changed = true;
        }
        if e.child == 0 {
            if self.main.at > e.at || (e.turn != 0 && self.main.turn != 0 && e.turn != self.main.turn && e.kind.phase().terminal()) {
                return changed;
            }
            if (e.kind == Kind::Begin || e.kind == Kind::Progress && e.turn != self.main.turn) && (self.main.phase.terminal() || self.main.turn != e.turn && e.turn != 0) {
                self.children.retain(|u| u.phase.live());
            }
            changed |= self.main.update(e, metadata);
            if let Some(ids) = &e.background {
                // Claude reports the remaining jobs at Stop, including ones we never saw start.
                // Reconcile the set instead of adding its length to the subagent count.
                for u in &mut self.children {
                    if u.phase.live() && !ids.contains(&u.id) && u.at <= e.at {
                        u.phase = Phase::Done;
                        u.at = e.at;
                        changed = true;
                    }
                }
                for &id in ids {
                    if self.children.len() < MAX && !self.children.iter().any(|u| u.id == id) {
                        let mut child = Unit::new(id, e.at);
                        child.at = e.at;
                        child.phase = Phase::Running;
                        self.children.push(child);
                        changed = true;
                    }
                }
            }
        } else {
            let idx = self.children.iter().position(|u| u.id == e.child);
            if idx.is_none() && (e.kind == Kind::Resume || self.children.len() >= MAX || metadata && e.kind.phase().terminal() && e.at < self.main.start) {
                return changed;
            }
            let index = idx.unwrap_or_else(|| {
                self.children.push(Unit::new(e.child, e.at));
                self.children.len() - 1
            });
            changed |= self.children[index].update(e, metadata);
        }
        if changed {
            self.changed = time;
        }
        changed
    }
}

/// A short-lived edge, separate from the persistent work list. Every monitor
/// consumes a sequence once, so repainting or hovering cannot replay a bounce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    pub serial: u64,
    pub client: Client,
    pub root: u64,
    pub child: bool,
    pub phase: Phase,
    pub at: u64,
    pub starts: usize,
    pub finishes: usize,
}
impl Notice {
    /// A conversation goes on, or waits for an answer. Everything else has time.
    pub fn pressing(&self) -> bool {
        self.phase.waiting() || !self.child && self.starts > 0 && self.phase == Phase::Running
    }
}
pub const NOTICE_MS: u64 = 2400;

/// A conversation has come to its end, with everything it had set going. What there is to tell about it is
/// kept here, as its row does not stay for long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finish {
    pub client: Client,
    pub root: u64,
    pub folder: String,
    pub title: String,
    /// How long it has taken.
    pub seconds: u64,
    pub good: bool,
}

impl Conversation {
    fn unit(&self, id: u64) -> Option<&Unit> {
        if id == 0 {
            Some(&self.main)
        } else {
            self.children.iter().find(|u| u.id == id)
        }
    }
}

#[derive(Default)]
pub struct Tracker {
    pub notice: Option<Notice>,
    /// Told once each: whoever tells of them takes them away.
    pub finished: Vec<Finish>,
    sequence: u64,
    pub rows: Vec<Conversation>,
    pub expanded: Option<(Client, u64)>,
    group_open: std::collections::HashMap<u64, bool>,
    pub revision: u64,
    next: u32,
    closed: Vec<(Client, u64, u64)>,
}
impl Tracker {
    pub fn live(&self) -> usize {
        self.rows.iter().filter(|r| r.phase().live()).count()
    }
    pub fn waiting(&self) -> usize {
        self.rows.iter().filter(|r| r.phase().waiting()).count()
    }
    pub fn unknown(&self) -> usize {
        self.rows.iter().filter(|r| r.phase() == Phase::Unknown).count()
    }
    pub fn children(&self) -> usize {
        self.rows.iter().map(|r| r.active_children()).sum()
    }
    pub fn groups(&self) -> impl Iterator<Item = &[Conversation]> {
        self.rows.chunk_by(|l, r| l.project != 0 && l.project == r.project)
    }
    pub fn open_group(&self, rows: &[Conversation]) -> bool {
        rows.len() < 2 || self.group_open.get(&rows[0].project).copied().unwrap_or_else(|| rows.iter().any(|r| r.phase().waiting() || self.expanded == Some((r.client, r.id))))
    }
    pub fn toggle_group(&mut self, id: u64) {
        let open = self.groups().find(|group| group.len() > 1 && group[0].project == id).map(|group| self.open_group(group));
        if let Some(open) = open {
            self.group_open.insert(id, !open);
            self.bump();
        }
    }
    pub fn projects(&self) -> usize {
        self.rows.iter().filter(|r| r.phase().live() && r.project != 0).map(|r| r.project).collect::<std::collections::HashSet<_>>().len()
    }
    pub fn headline(&self) -> Option<&Conversation> {
        self.rows.iter().find(|r| r.phase().waiting()).or_else(|| self.rows.iter().find(|r| r.phase().live())).or_else(|| self.rows.iter().max_by_key(|r| r.changed))
    }
    fn bump(&mut self) {
        self.group_open.retain(|project, _| self.rows.iter().any(|r| r.project == *project));
        self.revision = self.revision.wrapping_add(1);
    }
    pub fn notice_row(&self) -> Option<(Notice, &Conversation)> {
        let n = self.notice?;
        self.rows.iter().find(|r| r.id == n.root && r.client == n.client).map(|row| (n, row))
    }
    pub fn clear(&mut self, client: Client) {
        if self.notice.is_some_and(|n| n.client == client) {
            self.notice = None;
        }
        self.rows.retain(|r| r.client != client);
        self.closed.retain(|r| r.0 != client);
        self.bump();
    }
    pub fn apply(&mut self, mut e: Event, metadata: bool, time: u64) {
        let observed = if metadata && e.client == Client::Claude { e.at.max(e.verified) } else { e.at };
        if !e.valid() || observed > time + 60_000 || time.saturating_sub(observed) > STALE && e.kind.phase().live() {
            return;
        }
        let pos = self.rows.iter().position(|r| r.client == e.client && r.id == e.root);
        if metadata && e.client == Client::Claude && e.verified != 0 && e.child == 0 && e.kind.phase().live() {
            if let Some(i) = pos {
                let current = &mut self.rows[i].main;
                if current.at > e.at && !current.phase.terminal() {
                    // A verification renews liveness, not the sequence of the two sources.
                    // Do not replace a newer question or approval with the older busy flag.
                    current.verified = current.verified.max(e.verified);
                    if current.phase == Phase::Unknown {
                        current.phase = e.kind.phase();
                        self.rows[i].changed = time;
                        self.bump();
                    }
                    return;
                }
            }
        }
        if let Some(u) = pos.and_then(|i| self.rows[i].unit(e.child)) {
            if e.turn != 0 && u.turn != 0 && e.turn != u.turn && e.started != 0 && e.started / 1000 < u.start / 1000 {
                return;
            }
            // Codex completed_at is in seconds. An earlier millisecond in that
            // second is conclusive only for the same nonempty turn identifier.
            if metadata && e.client == Client::Codex && e.kind.phase().terminal() && e.turn != 0 && e.turn == u.turn && e.at < u.at && e.at / 1000 == u.at / 1000 {
                e.at = u.at;
            }
        }
        let idx = if let Some(p) = pos {
            p
        } else {
            if e.kind == Kind::Resume
                || e.kind.phase().terminal() && !e.background.as_ref().is_some_and(|tasks| !tasks.is_empty())
                || e.kind == Kind::Unknown
                || time.saturating_sub(observed) > STALE
                || self.closed.iter().any(|&(c, r, t)| c == e.client && r == e.root && t >= e.at)
            {
                return;
            }
            if self.rows.len() >= MAX {
                return;
            }
            self.next = self.next.wrapping_add(1);
            let mut main = Unit::new(0, e.at);
            if e.child != 0 {
                main.phase = Phase::Done;
            }
            self.rows.push(Conversation { client: e.client, id: e.root, main, children: vec![], project: 0, title: String::new(), folder: String::new(), number: self.next, changed: time });
            self.rows.len() - 1
        };
        let row = &mut self.rows[idx];
        let old = row.phase();
        let prior = row.unit(e.child).map(|u| (u.phase, u.turn, u.at));
        let children = row.active_children();
        let changed = row.update(&e, metadata, time);
        let serial = self.sequence;
        // Compare the specific root/child, not just the total: simultaneous starts
        // and finishes can cancel in the aggregate. Never animate an old snapshot.
        if let Some(unit) = row.unit(e.child).filter(|u| u.at == e.at && time.saturating_sub(e.at) < 5000) {
            let was_live = prior.is_some_and(|(p, _, _)| p.live());
            let new_turn = prior.is_some_and(|(_, turn, _)| turn != 0 && e.turn != 0 && turn != e.turn);
            let fresh = !metadata || e.started == 0 || time.saturating_sub(e.started) < 5000;
            let start = unit.phase.live() && fresh && matches!(e.kind, Kind::Begin | Kind::Progress) && (prior.is_none_or(|(p, _, at)| at == 0 || p.terminal()) || new_turn);
            let end = unit.phase.terminal() && was_live;
            let wait = unit.phase.waiting() && prior.is_none_or(|(p, _, _)| p != unit.phase);
            if wait {
                self.group_open.remove(&row.project);
            }
            // Neither what is still going on in the background, nor what somebody has stopped on purpose.
            let over = row.phase();
            if old.live() && matches!(over, Phase::Done | Phase::Failed) {
                self.finished.truncate(7);
                self.finished.push(Finish { client: e.client, root: e.root, folder: row.folder.clone(), title: row.title.clone(), seconds: row.elapsed(time), good: over == Phase::Done });
            }
            let after = row.active_children();
            let mut starts = usize::from(start);
            let mut finishes = usize::from(end);
            if e.child == 0 && e.background.is_some() && !metadata {
                starts += after.saturating_sub(children);
                finishes += children.saturating_sub(after);
            }
            if start || end || wait || starts + finishes > 0 {
                let phase = if end && e.child == 0 && row.phase() == Phase::Background { Phase::Background } else { unit.phase };
                if let Some(prev) = self.notice.filter(|n| time.saturating_sub(n.at) < 150 && !n.phase.waiting() && !wait) {
                    starts += prev.starts;
                    finishes += prev.finishes;
                }
                self.sequence = self.sequence.wrapping_add(1);
                self.notice = Some(Notice { serial: self.sequence, client: e.client, root: e.root, child: e.child != 0, phase, at: time, starts, finishes });
            }
        }
        if pos.is_none() || changed || old != row.phase() || self.sequence != serial {
            // Stable within a project, including when attention or counts change.
            self.rows.sort_by_key(|r| r.project);
            self.bump();
        }
    }
    pub fn prune(&mut self, time: u64) -> bool {
        let mut changed = false;
        if self.notice.is_some_and(|n| time.saturating_sub(n.at) >= NOTICE_MS) {
            self.notice = None;
            changed = true;
        }
        self.rows.retain_mut(|r| {
            let before = (r.phase(), r.active_children());
            r.main.expire(time);
            for u in &mut r.children {
                u.expire(time);
            }
            if before != (r.phase(), r.active_children()) {
                r.changed = time;
                changed = true;
            }
            let phase = r.phase();
            if phase.live() || time.saturating_sub(r.changed) < if phase == Phase::Unknown { 60_000 } else { NOTICE_MS } {
                return true;
            }
            // Silence is not a completion. A fresh process check can restore
            // an unknown row, even if the original state timestamp is unchanged.
            if phase == Phase::Unknown {
                changed = true;
                return false;
            }
            if self.closed.len() >= MAX * 2 {
                self.closed.remove(0);
            }
            self.closed.push((r.client, r.id, r.children.iter().map(|u| u.at).max().unwrap_or(0).max(r.main.at)));
            changed = true;
            false
        });
        if changed {
            self.bump();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Client::*;
    fn hook(c: Client, v: serde_json::Value, t: u64) -> Event {
        let mut e = Event::from_hook(c, &serde_json::to_vec(&v).unwrap()).unwrap();
        e.at = t;
        e
    }
    fn send(a: &mut Tracker, e: Event) {
        let t = e.at;
        a.apply(e, false, t);
    }
    #[test]
    fn edges_survive_parallel_work_and_ignore_heartbeats() {
        let mut a = Tracker::default();
        let mut e = Event::new(Codex, 10, Kind::Begin, 100);
        e.turn = 11;
        send(&mut a, e.clone());
        let start = a.notice.unwrap();
        assert_eq!(start.starts, 1);
        e.kind = Kind::Progress;
        e.at = 200;
        a.apply(e.clone(), true, 200);
        assert_eq!(a.notice, Some(start));
        e.child = 17;
        e.kind = Kind::Begin;
        e.at = 350;
        send(&mut a, e.clone());
        assert!(a.notice.unwrap().child);
        let n = a.notice.unwrap().serial;
        e.kind = Kind::Stop;
        e.at = 380;
        send(&mut a, e.clone());
        assert_eq!(a.live(), 1);
        let end = a.notice.unwrap();
        assert_eq!((end.starts, end.finishes, end.serial), (1, 1, n + 1));
        send(&mut a, e.clone());
        assert_eq!(a.notice, Some(end));
        a.prune(380 + NOTICE_MS);
        assert!(a.notice.is_none());
        e.child = 0;
        e.at = 3300;
        e.turn = 12;
        e.kind = Kind::Progress;
        a.apply(e, true, 3300);
        assert_eq!(a.notice.unwrap().starts, 1);
    }
    #[test]
    fn the_end_of_a_conversation_is_told_once_and_only_when_all_of_it_is_over() {
        let mut a = Tracker::default();
        let mut e = Event::new(Claude, 5, Kind::Begin, 1_000);
        e.project(r"D:\Code\Smooth Pro");
        e.title = "Check the layout".into();
        send(&mut a, e.clone());
        let mut child = e.clone();
        (child.child, child.at) = (9, 2_000);
        send(&mut a, child.clone());
        (e.kind, e.at) = (Kind::Stop, 60_000);
        send(&mut a, e.clone());
        assert!(a.finished.is_empty(), "a task of it goes on");
        (child.kind, child.at) = (Kind::Stop, 63_000);
        send(&mut a, child);
        let told = Finish { client: Claude, root: 5, folder: "Smooth Pro".into(), title: "Check the layout".into(), seconds: 62, good: true };
        assert_eq!(std::mem::take(&mut a.finished), vec![told]);
        send(&mut a, e.clone());
        assert!(a.finished.is_empty());
        // The next turn ends in an error, the one after that is stopped by hand.
        for (kind, at, told) in [(Kind::Failed, 70_000, vec![false]), (Kind::Interrupted, 80_000, vec![])] {
            (e.kind, e.at) = (Kind::Begin, at);
            send(&mut a, e.clone());
            (e.kind, e.at) = (kind, at + 5_000);
            send(&mut a, e.clone());
            assert_eq!(std::mem::take(&mut a.finished).iter().map(|f| f.good).collect::<Vec<_>>(), told);
        }
    }
    #[test]
    fn same_second_completion_closes_only_the_matching_live_turn() {
        let mut a = Tracker::default();
        let mut e = Event::new(Codex, 1, Kind::Begin, 10_802);
        e.turn = 2;
        send(&mut a, e.clone());
        e.kind = Kind::Stop;
        e.at = 10_000;
        e.started = 10_000;
        e.turn = 1;
        a.apply(e.clone(), true, 11_500);
        assert_eq!(a.live(), 1);
        e.turn = 2;
        a.apply(e, true, 11_500);
        assert_eq!(a.live(), 0);
    }
    #[test]
    fn delayed_metadata_of_an_earlier_turn_cannot_steal_a_newer_turn() {
        let mut a = Tracker::default();
        let mut e = Event::new(Codex, 2, Kind::Begin, 20_000);
        e.turn = 22;
        send(&mut a, e.clone());
        let mut old = e.clone();
        old.turn = 11;
        old.kind = Kind::Progress;
        old.started = 10_000;
        old.at = 20_500;
        a.apply(old, true, 21_000);
        e.kind = Kind::Stop;
        e.at = 21_200;
        send(&mut a, e);
        assert_eq!(a.live(), 0);
    }
    #[test]
    fn loaded_history_is_quiet_but_a_live_completion_fires_once() {
        let mut a = Tracker::default();
        let mut e = Event::new(Claude, 1, Kind::Progress, 9950);
        e.started = 12;
        a.apply(e.clone(), true, 10000);
        assert!(a.notice.is_none());
        e.kind = Kind::Stop;
        e.at = 10100;
        a.apply(e.clone(), true, 10100);
        assert_eq!(a.notice.unwrap().finishes, 1);
        let n = a.notice.unwrap();
        e.at += 10;
        send(&mut a, e);
        assert_eq!(a.notice.unwrap().serial, n.serial);
    }
    #[test]
    fn ordinary_calls_cannot_create_or_finish_work() {
        let mut a = Tracker::default();
        let v = serde_json::json!({"session_id":"s","cwd":r"G:\Tools\Smooth","hook_event_name":"UserPromptSubmit","prompt":"private","session_title":"Motion review"});
        let e = hook(Claude, v, 10);
        let bytes = serde_json::to_string(&e).unwrap();
        assert!(!bytes.contains("private") && !bytes.contains("Tools"));
        send(&mut a, e);
        for i in 1..101 {
            let v = serde_json::json!({"session_id":"s","hook_event_name":"PostToolUse","tool_name":"Bash","tool_use_id":i.to_string(),"tool_response":"private"});
            send(&mut a, hook(Claude, v, i + 10));
        }
        assert_eq!((a.live(), a.children(), a.waiting()), (1, 0, 0));
        assert_eq!(a.rows[0].folder, "Smooth");
        assert_eq!(a.rows[0].title, "Motion review");
        assert_eq!(a.revision, 1);
    }
    #[test]
    fn parent_stop_and_background_registry_are_reconciled() {
        let mut a = Tracker::default();
        let stop =
            hook(Claude, serde_json::json!({"hook_event_name":"Stop","session_id":"parent","last_assistant_message":"private","background_tasks":[{"id":"a","command":"private"},{"id":"b"}]}), 300);
        let mut late = Tracker::default();
        send(&mut late, stop.clone());
        assert_eq!((late.live(), late.children()), (1, 2));
        for id in ["a", "c", "a"] {
            send(&mut a, hook(Claude, serde_json::json!({"hook_event_name":"SubagentStart","session_id":"parent","agent_id":id,"agent_type":"Explore"}), 200));
        }
        send(&mut a, stop);
        assert_eq!((a.live(), a.children(), a.rows[0].phase()), (1, 2, Phase::Background));
        send(&mut a, hook(Claude, serde_json::json!({"hook_event_name":"SubagentStop","session_id":"parent","agent_id":"a"}), 400));
        assert_eq!(a.children(), 1);
        send(&mut a, hook(Claude, serde_json::json!({"hook_event_name":"Stop","session_id":"parent","background_tasks":[]}), 500));
        assert_eq!(a.live(), 0);
    }
    #[test]
    fn antigravity_retains_background_without_guessing_the_count() {
        let mut a = Tracker::default();
        let v = |idle| serde_json::json!({"conversationId":"abc","hookEventName":"Stop","fullyIdle":idle,"workspacePaths":["G:/Code/Example"]});
        send(&mut a, hook(Antigravity, serde_json::json!({"conversationId":"abc","hookEventName":"PreInvocation"}), 10));
        send(&mut a, hook(Antigravity, v(false), 11));
        assert_eq!(a.headline().unwrap().phase(), Phase::Background);
        assert_eq!(a.children(), 0);
        let sub = serde_json::json!({"rootConversationId":"abc","conversationId":"def","hookEventName":"PreInvocation"});
        send(&mut a, hook(Antigravity, sub.clone(), 12));
        send(&mut a, hook(Antigravity, sub, 13));
        assert_eq!((a.live(), a.children()), (1, 1));
        send(&mut a, hook(Antigravity, v(true), 20));
        assert_eq!((a.live(), a.children()), (0, 0));
    }
    #[test]
    fn approval_is_scoped_to_one_child_and_survives_an_unrelated_update() {
        let mut a = Tracker::default();
        let mut e = Event::new(Codex, 42, Kind::Begin, 100);
        e.project("G:/Tools/Smooth");
        send(&mut a, e.clone());
        e.child = 7;
        e.kind = Kind::Approval;
        e.wait_key = 123;
        send(&mut a, e.clone());
        e.kind = Kind::Progress;
        e.at = 120;
        a.apply(e.clone(), true, 120);
        e.kind = Kind::Resume;
        e.wait_key = 456;
        send(&mut a, e.clone());
        assert_eq!((a.live(), a.waiting(), a.children()), (1, 1, 1));
        e.wait_key = 123;
        send(&mut a, e.clone());
        assert_eq!(a.waiting(), 0);
        e.kind = Kind::Input;
        e.at = 130;
        send(&mut a, e.clone());
        assert_eq!(a.rows[0].phase(), Phase::Input);
        e.at = 110;
        e.kind = Kind::Stop;
        send(&mut a, e);
        assert_eq!(a.waiting(), 1);
    }
    #[test]
    fn a_running_session_with_a_verified_process_outlives_the_idle_timeout() {
        let mut a = Tracker::default();
        let mut e = Event::new(Claude, 77, Kind::Progress, 1_000);
        e.started = 1_000;
        e.verified = 3_700_000;
        a.apply(e.clone(), true, 3_700_000);
        a.prune(3_700_010);
        assert_eq!(a.live(), 1);
        assert_eq!(a.rows[0].elapsed(3_700_000), 3699);
        assert!(a.notice.is_none());
        // A later stop must outrank an old descriptor even when that descriptor is rechecked.
        send(&mut a, Event::new(Claude, 77, Kind::Stop, 3_700_100));
        e.verified += 60_000;
        a.apply(e, true, 3_760_000);
        assert_eq!(a.live(), 0);
    }
    #[test]
    fn verified_busy_descriptor_keeps_newer_hook_alive_without_overwriting_its_wait() {
        let mut a = Tracker::default();
        let mut e = Event::new(Claude, 80, Kind::Progress, 10_000);
        e.started = 10_000;
        e.verified = 61_000;
        a.apply(e.clone(), true, 61_000);
        let mut ask = Event::new(Claude, 80, Kind::Approval, 65_000);
        ask.wait_key = 51;
        send(&mut a, ask);
        e.verified = 65_000 + STALE;
        a.apply(e, true, 65_000 + STALE);
        a.prune(65_001 + STALE);
        assert_eq!((a.live(), a.waiting()), (1, 1));
        send(&mut a, Event::new(Claude, 80, Kind::Stop, 65_002 + STALE));
        assert_eq!(a.live(), 0);
    }

    #[test]
    fn a_verified_session_can_resume_after_an_unknown_period_without_reviving_completed_work() {
        let mut a = Tracker::default();
        let mut live = Event::new(Claude, 81, Kind::Progress, 10_000);
        live.started = 10_000;
        live.verified = 10_000;
        a.apply(live.clone(), true, 10_000);
        a.prune(10_001 + STALE);
        a.prune(80_000 + STALE);
        assert!(a.rows.is_empty());
        live.verified = 90_000 + STALE;
        a.apply(live.clone(), true, 90_000 + STALE);
        assert_eq!(a.live(), 1);
        send(&mut a, Event::new(Claude, 81, Kind::Stop, 90_002 + STALE));
        a.prune(101_000 + STALE);
        live.verified = 110_000 + STALE;
        a.apply(live, true, 110_001 + STALE);
        assert_eq!(a.live(), 0);
    }

    #[test]
    fn clients_and_projects_do_not_collapse_and_silence_is_not_success() {
        let mut a = Tracker::default();
        for client in Client::ALL {
            for id in 1..=3 {
                let mut e = Event::new(client, id, Kind::Begin, 100);
                e.project(if id == 1 { "G:/A" } else { r"G:\B" });
                send(&mut a, e);
            }
        }
        assert_eq!((a.live(), a.projects()), (9, 2));
        a.clear(Claude);
        assert_eq!(a.live(), 6);
        a.prune(100 + STALE + 1);
        assert_eq!((a.live(), a.unknown()), (0, 6));
        a.prune(100 + STALE + 61_000);
        assert!(a.rows.is_empty());
        a.apply(Event::new(Codex, 22, Kind::Progress, 1), true, STALE + 1000);
        assert!(a.rows.is_empty());
    }
}

#[cfg(test)]
mod directory_tests {
    use super::*;
    #[test]
    fn all_sources_share_one_folder_and_keep_each_chat() {
        let mut a = Tracker::default();
        for (client, path) in [(Client::Codex, r"\\?\G:\Data\AI 工作\"), (Client::Claude, "g:/data/./temp/../AI 工作/"), (Client::Antigravity, "file:///G%3A/Data/AI%20%E5%B7%A5%E4%BD%9C")] {
            let mut e = Event::new(client, 9, Kind::Begin, 100);
            e.project(path);
            assert_eq!(e.folder, "AI 工作");
            a.apply(e, true, 100);
        }
        assert_eq!((a.projects(), a.live(), a.groups().count()), (1, 3, 1));
        let id = a.rows[0].project;
        assert!(!a.open_group(&a.rows));
        a.toggle_group(id);
        assert!(a.open_group(&a.rows));
        a.toggle_group(id);
        a.apply(Event::new(Client::Claude, 9, Kind::Approval, 200), false, 200);
        assert!(a.open_group(&a.rows));
        assert_eq!(a.waiting(), 1);
        let mut other = Event::new(Client::Claude, 10, Kind::Begin, 210);
        other.project("F:/Data/AI 工作");
        a.apply(other, true, 210);
        assert_eq!((a.projects(), a.groups().count()), (2, 2));
    }
    #[test]
    fn paths_are_matched_at_the_directory_boundary() {
        assert_eq!(directory(r"\\?\UNC\server\share\a\b\.."), directory("file://server/share/a"));
        assert_eq!(directory("file://localhost/D:/a%23b"), "D:/a#b");
        assert_ne!(directory("D:/a%20b"), directory("file:///D:/a%20b"));
        assert_ne!(directory("D:/work"), directory("D:/work/sub"));
        assert_ne!(directory("E:/work"), directory("D:/work"));
        assert_eq!(directory("G:/../a//b/"), "G:/a/b");
    }
}
