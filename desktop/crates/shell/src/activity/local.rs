//! Read-only metadata adapters. These schemas are version-specific, so a
//! missing field, a locked database or a stale source must never mean "done".
use super::{connected, location};
use crate::jobs::{Link, Msg};
use smooth_core::activity::{key, now, short, Client, Event, Kind};
use smooth_core::config::Ai;
use smooth_platform::{sqlite::Db, util};
use std::collections::HashMap;
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc::{self, RecvTimeoutError, Sender},
};
use std::time::{Duration, SystemTime};

pub struct Watcher {
    pub id: u64,
    _stop: Sender<()>,
}
static NEXT: AtomicU64 = AtomicU64::new(1);
const WINDOW: u64 = 3_600_000;

fn number(value: &str) -> u64 {
    value.parse().unwrap_or_default()
}
const CODEX: &CStr = c"SELECT thread_id,turn_id,status,started_at,completed_at,
  (SELECT created_at_ms FROM thread_items i WHERE i.thread_id=t.thread_id AND i.turn_id=t.turn_id
    ORDER BY i.rollout_ordinal DESC LIMIT 1)
  FROM thread_turns t
  WHERE status='inProgress' OR completed_at>=?1 ORDER BY t.rowid DESC";
const ROOT: &CStr = c"WITH RECURSIVE family(id,depth) AS (
  SELECT ?1,0 UNION ALL SELECT e.parent_thread_id,depth+1 FROM family f
  JOIN thread_spawn_edges e ON f.id=e.child_thread_id WHERE depth<12)
  SELECT t.id,t.cwd,t.name,p.name,(SELECT agent_nickname FROM threads WHERE id=?1)
  FROM family f JOIN threads t ON t.id=f.id LEFT JOIN projects p ON p.id=t.project_id
  ORDER BY depth DESC LIMIT 1";
fn codex(history: &Db, state: &Db, ms: u64) -> Option<Vec<Event>> {
    let rows = history.rows(CODEX, (ms.saturating_sub(60_000) / 1000) as i64)?;
    let mut newest = HashMap::new();
    for row in rows {
        let [id, turn, status, started, ended, item] = <[String; 6]>::try_from(row).ok()?;
        let at = (number(&started) * 1000).max(number(&ended) * 1000).max(number(&item));
        if at == 0 || ms.saturating_sub(at) > WINDOW {
            continue;
        }
        if newest.get(&id).is_some_and(|(prior, _, _, _)| *prior >= at) {
            continue;
        }
        let kind = match status.as_str() {
            "inProgress" => Kind::Progress,
            "completed" => Kind::Stop,
            "failed" => Kind::Failed,
            "interrupted" => Kind::Interrupted,
            _ => Kind::Unknown,
        };
        newest.insert(id, (at, turn, kind, number(&started) * 1000));
    }
    let mut events = vec![];
    for (id, (at, turn, kind, started)) in newest {
        let Some(row) = state.by_id(ROOT, &id)?.pop() else { continue };
        let [root, path, name, project, agent] = <[String; 5]>::try_from(row).ok()?;
        let mut e = Event::new(Client::Codex, key(&root), kind, at);
        e.started = started;
        e.turn = key(&turn);
        e.project(&path);
        // threads.title can be a verbatim first prompt. Only use the dedicated name field.
        e.title = short(&name, 80);
        if e.folder.is_empty() && !project.is_empty() {
            e.folder = short(&project, 48);
        }
        if root != id {
            e.child = key(&id);
            e.alias = short(&agent, 32);
        }
        events.push(e);
    }
    Some(events)
}

const AG: &CStr = c"SELECT conversation_id,status,not_fully_idle,killed,
    cast(strftime('%s',last_modified_time) as int),workspace_uris,title,agent_name,
    parent_conversation_id,cast(strftime('%s',last_user_input_time) as int)
    FROM conversation_summaries WHERE last_modified_time>=datetime(?1,'unixepoch') ORDER BY last_modified_time DESC LIMIT 192";
const AG_PARENT: &CStr = c"SELECT conversation_id,workspace_uris,title,parent_conversation_id
    FROM conversation_summaries WHERE conversation_id=?1 LIMIT 1";
fn antigravity(db: &Db, ms: u64) -> Option<Vec<Event>> {
    let mut out = vec![];
    for row in db.rows(AG, (ms.saturating_sub(WINDOW) / 1000) as i64)? {
        let [id, status, background, killed, stamp, mut paths, mut title, agent, mut parent, start] = <[String; 10]>::try_from(row).ok()?;
        let at = number(&stamp) * 1000;
        if at == 0 || ms.saturating_sub(at) > WINDOW || id.is_empty() {
            continue;
        }
        let kind = match status.as_str() {
            _ if killed == "1" => Kind::Interrupted,
            "CASCADE_RUN_STATUS_WAITING_FOR_USER_INPUT" => Kind::Input,
            "CASCADE_RUN_STATUS_WAITING_FOR_APPROVAL" => Kind::Approval,
            "CASCADE_RUN_STATUS_RUNNING" => Kind::Progress,
            _ if background == "1" => Kind::Background,
            "CASCADE_RUN_STATUS_IDLE" => Kind::Stop,
            "CASCADE_RUN_STATUS_ERROR" => Kind::Failed,
            _ => Kind::Unknown,
        };
        let mut root = id.clone();
        for _ in 0..12 {
            if parent.is_empty() || parent == root {
                break;
            }
            root = parent;
            let Some(r) = db.by_id(AG_PARENT, &root)?.pop() else {
                title.clear();
                break;
            };
            let [_, workspace, name, up] = <[String; 4]>::try_from(r).ok()?;
            title = name;
            if !workspace.is_empty() {
                paths = workspace;
            }
            parent = up;
        }
        let mut e = Event::new(Client::Antigravity, key(&root), kind, at);
        if root != id {
            e.child = key(&id);
            e.alias = short(&agent, 32);
        }
        if let Ok(list) = serde_json::from_str::<Vec<String>>(&paths) {
            if let Some(path) = list.first() {
                e.project(path);
            }
        }
        e.title = short(&title, 80);
        e.started = number(&start) * 1000;
        out.push(e);
    }
    Some(out)
}

/// Claude Code's small process descriptors. Never open project transcripts.
#[derive(Default)]
struct ClaudeSessions {
    cache: HashMap<PathBuf, Descriptor>,
}
struct Descriptor {
    modified: SystemTime,
    pid: u32,
    generation: Option<u64>,
    event: Event,
}
impl Descriptor {
    fn read(path: &Path, modified: SystemTime) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let doc: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let id = doc["sessionId"].as_str()?;
        let pid = u32::try_from(doc["pid"].as_u64()?).ok()?;
        let at = doc["updatedAt"].as_u64()?;
        let kind = match doc["status"].as_str().unwrap_or_default() {
            "busy" | "running" => Kind::Progress,
            "waiting_for_input" => Kind::Input,
            "waiting_for_approval" => Kind::Approval,
            "idle" => Kind::Stop,
            _ => Kind::Unknown,
        };
        let mut event = Event::new(Client::Claude, key(id), kind, at);
        event.started = doc["statusUpdatedAt"].as_u64().unwrap_or(at);
        event.project(doc["cwd"].as_str().unwrap_or(""));
        event.title = short(doc["name"].as_str().unwrap_or(""), 80);
        let generation = doc["procStart"].as_str().and_then(|s| s.parse::<u64>().ok()).or_else(|| doc["procStart"].as_u64());
        Some(Self { modified, pid, generation, event })
    }
}
impl ClaudeSessions {
    fn scan(&mut self, dir: &Path, ms: u64) -> Option<Vec<Event>> {
        let mut next = HashMap::new();
        let mut events = vec![];
        for f in std::fs::read_dir(dir).ok()?.flatten() {
            let path = f.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Ok(meta) = f.metadata() else { continue };
            if !meta.is_file() || meta.len() > 65536 || meta.file_type().is_symlink() {
                continue;
            }
            let Ok(modified) = meta.modified() else { continue };
            let Some(d) = self.cache.remove(&path).filter(|v| v.modified == modified).or_else(|| Descriptor::read(&path, modified)) else {
                continue;
            };
            if !util::process_path(d.pid).is_some_and(|p| p.to_lowercase().ends_with("\\claude.exe")) {
                continue;
            }
            let mut e = d.event.clone();
            if let Some(born) = d.generation {
                if util::process_generation(d.pid) != Some(born) {
                    continue;
                }
                if matches!(e.kind, Kind::Progress | Kind::Input | Kind::Approval) {
                    // Renew a live process once per minute without advancing the event clock.
                    e.verified = ms / 60_000 * 60_000;
                }
            }
            if ms.saturating_sub(e.at.max(e.verified)) < WINDOW {
                events.push(e);
            }
            next.insert(path, d);
        }
        self.cache = next;
        Some(events)
    }
}

/// Two known timestamps can fall between successive reads. Replay both
/// edges together only for a newly observed turn, never from startup history
/// or a descriptor carrying only a last-change timestamp.
fn finished_between_reads(checked: Option<u64>, ms: u64, old: Option<&Event>, e: &Event) -> Option<Event> {
    let since = checked?;
    if ms.saturating_sub(since) > 4500
        || !matches!(e.kind, Kind::Stop | Kind::Failed | Kind::Interrupted)
        || e.client == Client::Claude
        || e.started == 0
        || e.started > e.at
        || e.started / 1000 < since / 1000
        || old.is_some_and(|o| e.started <= o.started || (e.turn != 0 && e.turn == o.turn))
    {
        return None;
    }
    let mut begin = e.clone();
    begin.kind = Kind::Progress;
    begin.at = e.started;
    Some(begin)
}

struct Source {
    client: Client,
    path: PathBuf,
    second: Option<PathBuf>,
    db: Option<Db>,
    other: Option<Db>,
    version: Option<(String, String)>,
    sessions: ClaudeSessions,
    last: Vec<Event>,
    checked: Option<u64>,
    failures: u8,
}
impl Source {
    fn new(client: Client, path: PathBuf, second: Option<PathBuf>) -> Self {
        Self { client, path, second, db: None, other: None, version: None, sessions: Default::default(), last: vec![], checked: None, failures: 0 }
    }
    fn read(&mut self, ms: u64) -> Option<Option<Vec<Event>>> {
        if self.client == Client::Claude {
            return self.sessions.scan(&self.path, ms).map(Some);
        }
        if self.db.is_none() {
            self.db = Db::open(&self.path);
        }
        let db = self.db.as_ref()?;
        let version = |d: &Db| d.rows(c"PRAGMA data_version", 0)?.pop()?.pop();
        let pair = if let Some(other) = &self.second {
            if self.other.is_none() {
                self.other = Db::open(other);
            }
            (version(db)?, version(self.other.as_ref()?)?)
        } else {
            (version(db)?, String::new())
        };
        if self.version.as_ref() == Some(&pair) {
            return Some(None);
        }
        let data = if self.client == Client::Codex { codex(db, self.other.as_ref()?, ms)? } else { antigravity(db, ms)? };
        self.version = Some(pair);
        Some(Some(data))
    }
}

pub fn observe(link: &Link, cfg: &Ai) -> Option<Watcher> {
    let selected = [cfg.activity_codex, cfg.activity_claude, cfg.activity_antigravity];
    if !selected.contains(&true) {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    let link = link.clone();
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    util::thread("work-center", move || {
        let mut sources: Vec<Source> = vec![];
        let mut ready = 0;
        let mut round = 0u8;
        loop {
            // Clients may launch, install hooks or create a database after the taskbar.
            // Keep live handles and the last snapshot when the configuration did not change.
            if round == 0 {
                let mut next = vec![];
                for (client, enabled) in Client::ALL.into_iter().zip(selected) {
                    if !enabled {
                        continue;
                    }
                    let Some(config) = location(client).filter(|p| connected(client, p)) else { continue };
                    let Some(home) = config.parent() else { continue };
                    let mut keep = |path: PathBuf, second: Option<PathBuf>| {
                        let existing = sources.iter().position(|s| s.client == client && s.path == path && s.second == second);
                        next.push(existing.map(|i| sources.swap_remove(i)).unwrap_or_else(|| Source::new(client, path, second)));
                    };
                    match client {
                        Client::Codex => keep(home.join("thread_history_1.sqlite"), Some(home.join("state_5.sqlite"))),
                        Client::Claude => keep(home.join("sessions"), None),
                        Client::Antigravity => {
                            if let Some(base) = home.parent() {
                                for name in ["antigravity", "antigravity-cli", "antigravity-ide"] {
                                    let p = base.join(name).join("conversation_summaries.db");
                                    if p.is_file() {
                                        keep(p, None);
                                    }
                                }
                            }
                        }
                    }
                }
                sources = next;
            }
            round = (round + 1) % 3;
            let mut mask = 0;
            let mut events = vec![];
            let ms = now();
            for s in &mut sources {
                if let Some(update) = s.read(ms) {
                    mask |= s.client.bit();
                    s.failures = 0;
                    let checked = s.checked.replace(ms);
                    let Some(mut data) = update else { continue };
                    data.sort_by_key(|e| (e.root, e.child));
                    if data == s.last {
                        continue;
                    }
                    let pos = |e: &Event| (e.root, e.child);
                    for e in &data {
                        let old = s.last.binary_search_by_key(&pos(e), pos).ok().map(|i| &s.last[i]);
                        if old != Some(e) {
                            if let Some(begin) = finished_between_reads(checked, ms, old, e) {
                                events.push(begin);
                            }
                            events.push(e.clone());
                        }
                    }
                    for old in &s.last {
                        if matches!(old.kind, Kind::Progress | Kind::Input | Kind::Approval | Kind::Background) && data.binary_search_by_key(&pos(old), pos).is_err() {
                            let mut missing = old.clone();
                            missing.kind = Kind::Unknown;
                            events.push(missing);
                        }
                    }
                    s.last = data;
                } else {
                    s.checked = None;
                    s.failures = s.failures.saturating_add(1);
                    s.db = None;
                    s.other = None;
                    s.version = None;
                    if s.failures == 3 {
                        for mut e in s.last.drain(..).filter(|e| matches!(e.kind, Kind::Begin | Kind::Progress | Kind::Background | Kind::Approval | Kind::Input)) {
                            e.kind = Kind::Unknown;
                            events.push(e);
                        }
                    }
                }
            }
            if mask != ready || !events.is_empty() {
                ready = mask;
                link.send(Msg::WorkState(id, ready, events));
            }
            if !matches!(rx.recv_timeout(Duration::from_millis(1500)), Err(RecvTimeoutError::Timeout)) {
                break;
            }
        }
    });
    Some(Watcher { id, _stop: tx })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_completed_turns_are_coalesced_only_after_a_fresh_read() {
        let mut e = Event::new(Client::Codex, 1, Kind::Stop, 11_500);
        e.started = 11_000;
        e.turn = 9;
        let mut a = smooth_core::activity::Tracker::default();
        assert!(finished_between_reads(None, 12_000, None, &e).is_none());
        assert!(finished_between_reads(Some(2000), 12_000, None, &e).is_none());
        let begin = finished_between_reads(Some(10_500), 12_000, None, &e).unwrap();
        assert!(finished_between_reads(Some(10_500), 12_000, Some(&begin), &e).is_none());
        a.apply(begin, true, 12_000);
        a.apply(e.clone(), true, 12_000);
        let notice = a.notice.unwrap();
        assert_eq!((a.live(), notice.starts, notice.finishes), (0, 1, 1));
        a.apply(e.clone(), true, 12_400);
        assert_eq!(a.notice, Some(notice));
        e.client = Client::Claude;
        assert!(finished_between_reads(Some(10_500), 12_000, None, &e).is_none());
        a.prune(15_000);
        assert!(a.rows.is_empty() && a.notice.is_none());
    }
    #[test]
    fn groups_local_file_urls_and_windows_paths() {
        let mut e = Event::new(Client::Antigravity, 1, Kind::Progress, 1);
        e.project("file:///G%3A/Tools/AI%20work");
        assert_eq!(e.folder, "AI work");
        assert_eq!(e.project, key("g:/tools/ai work"));
    }
    #[test]
    #[ignore = "Read-only metadata check on an interactive installation; print counts only"]
    fn installed_sources() {
        let ms = now();
        let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let mut a = smooth_core::activity::Tracker::default();
        let start = std::time::Instant::now();
        for client in Client::ALL {
            let events = match client {
                Client::Claude => ClaudeSessions::default().scan(&home.join(".claude/sessions"), ms).unwrap(),
                Client::Codex => codex(&Db::open(&home.join(".codex/thread_history_1.sqlite")).unwrap(), &Db::open(&home.join(".codex/state_5.sqlite")).unwrap(), ms).unwrap(),
                Client::Antigravity => antigravity(&Db::open(&home.join(".gemini/antigravity/conversation_summaries.db")).unwrap(), ms).unwrap(),
            };
            let before = a.live();
            for e in events {
                a.apply(e, true, ms);
            }
            eprintln!("{} active roots {}", client.label(), a.live() - before);
        }
        eprintln!("read-only metadata in {:?}, {} projects, {} named roots, {} waiting", start.elapsed(), a.projects(), a.rows.iter().filter(|r| !r.title.is_empty()).count(), a.waiting());
    }
}
