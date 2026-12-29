//! One-way status hooks. No control of tools. Antigravity expects an empty JSON reply.
use serde_json::{json, Value};
use smooth_core::activity::{Client, Event};
mod local;
use std::io::Read;
use std::path::{Path, PathBuf};

pub fn relay(name: &str) {
    let client = match name {
        "codex" => Client::Codex,
        "claude" => Client::Claude,
        "antigravity" => Client::Antigravity,
        _ => return,
    };
    let mut input = std::io::stdin().lock();
    let mut bytes = Vec::new();
    if crate::win::there() && input.by_ref().take(16 * 1024 * 1024).read_to_end(&mut bytes).is_ok() {
        if let Some(e) = Event::from_hook(client, &bytes) {
            crate::win::relay_event(&e);
        }
    }
    let _ = std::io::copy(&mut input, &mut std::io::sink());
    if matches!(client, Client::Antigravity | Client::Codex) {
        use std::io::Write;
        let _ = std::io::stdout().write_all(b"{}\n");
    }
}

fn location(client: Client) -> Option<PathBuf> {
    let (var, dir, file) = match client {
        Client::Antigravity => return Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".gemini/config/hooks.json")),
        Client::Codex => ("CODEX_HOME", ".codex", "hooks.json"),
        Client::Claude => ("CLAUDE_CONFIG_DIR", ".claude", "settings.json"),
    };
    let base = std::env::var_os(var).filter(|p| !p.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(dir)))?;
    Some(base.join(file))
}
fn command(exe: &Path, client: Client) -> Result<String, String> {
    let exe = exe.to_str().ok_or("Invalid path")?.replace('\\', "/");
    if exe.contains(['"', '\'', '\x60', '$', '%', '!', '&', '|', '<', '>', ';', '\r', '\n']) {
        return Err("Use a simple installation folder for the AI bridge.".into());
    }
    if client == Client::Antigravity {
        return Ok(format!("\"{}\" --ai-hook antigravity", exe.replace('/', "\\")));
    }
    let name = if client == Client::Codex { "codex" } else { "claude" };
    let path = if exe.contains([' ', '(', ')']) { format!("\"{exe}\"") } else { exe };
    Ok(format!("{path} --ai-hook {name}"))
}
fn events(client: Client) -> &'static [&'static str] {
    match client {
        Client::Antigravity => &["PreInvocation", "PreToolUse", "PostToolUse", "Stop"],
        Client::Codex => &["UserPromptSubmit", "SubagentStart", "SubagentStop", "PreToolUse", "PostToolUse", "PermissionRequest", "Interrupt", "Stop", "SessionEnd"],
        Client::Claude => &[
            "UserPromptSubmit",
            "SubagentStart",
            "SubagentStop",
            "Notification",
            "PermissionDenied",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "PermissionRequest",
            "Stop",
            "StopFailure",
            "SessionEnd",
        ],
    }
}
fn merge(root: &mut Value, client: Client, command: &str, enable: bool) -> Result<(), String> {
    let obj = root.as_object_mut().ok_or("Expected a JSON object")?;
    if client == Client::Antigravity {
        // Native Antigravity has named groups, and Stop is a flat handler array.
        let key = "smooth-pro-activity";
        let handler = json!({"type":"command","command":command,"timeout":2});
        let group = json!([{"matcher":".*", "hooks":[handler]}]);
        let legacy = json!({"PreToolUse":group,"PostToolUse":group,"Stop":[handler]});
        let questions = json!([{"matcher":"^(ask_user|ask_user_question|request_user_input)$","hooks":[handler]}]);
        let definition = json!({"PreInvocation":[handler],"PreToolUse":questions,"PostToolUse":questions,"Stop":[handler]});
        if let Some(prior) = obj.get(key) {
            if prior != &definition && prior != &legacy {
                return Err("An existing Antigravity group has a different definition. Left it untouched.".into());
            }
        }
        if enable {
            obj.insert(key.into(), definition);
        } else {
            obj.remove(key);
        }
        return Ok(());
    }
    if !enable && !obj.contains_key("hooks") {
        return Ok(());
    }
    let hooks = obj.entry("hooks").or_insert(json!({})).as_object_mut().ok_or("Invalid hooks object")?;
    for &event in events(client) {
        if !enable && !hooks.contains_key(event) {
            continue;
        }
        let groups = hooks.entry(event).or_insert(json!([])).as_array_mut().ok_or("Invalid hook group")?;
        groups.retain_mut(|group| {
            let Some(items) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let old = items.len();
            items.retain(|entry| entry.get("command").and_then(Value::as_str) != Some(command));
            old == items.len() || !items.is_empty()
        });
        if enable {
            let mut handler = json!({"type":"command","command":command,"timeout":3});
            if event != "SessionEnd" {
                handler["async"] = json!(true);
            }
            let matcher = match event {
                "PreToolUse" => Some("^(AskUserQuestion|ExitPlanMode|request_user_input)$"),
                "Notification" => Some("^(permission_prompt|elicitation_dialog)$"),
                _ => None,
            };
            let mut group = json!({"hooks":[handler]});
            if let Some(m) = matcher {
                group["matcher"] = json!(m);
            }
            groups.push(group);
        } else if groups.is_empty() {
            hooks.remove(event);
        }
    }
    if hooks.is_empty() {
        obj.remove("hooks");
    }
    Ok(())
}
fn change(path: &Path, client: Client, exe: &Path, enable: bool) -> Result<(), String> {
    let read = || match std::fs::read(path) {
        Ok(b) => Ok(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(b"{}".to_vec()),
        Err(e) => Err(e.to_string()),
    };
    let before = read()?;
    let mut doc: Value = serde_json::from_slice(before.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&before)).map_err(|e| e.to_string())?;
    let old = doc.clone();
    // Keep a trusted, already installed bridge in the sibling directory. Running
    // Connect again must not install a second handler for the same IPC host.
    let active = installations(exe).into_iter().filter(|path| path.is_file() || !enable).filter_map(|p| command(&p, client).ok()).find(|cmd| uses(&doc, client, |actual| actual == cmd));
    let cmd = active.unwrap_or(command(exe, client)?);
    merge(&mut doc, client, &cmd, enable)?;
    if doc == old {
        return Ok(());
    }
    if path.exists() {
        let backup = path.with_extension("json.before-smooth-pro-7");
        if !backup.exists() {
            std::fs::copy(path, backup).map_err(|e| e.to_string())?;
        }
    }
    if read()? != before {
        return Err("Configuration changed while updating".into());
    }
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n";
    smooth_core::store::write_atomic(path, text.as_bytes()).map_err(|e| e.to_string())
}
pub fn configure(enable: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    for client in [Client::Codex, Client::Claude, Client::Antigravity] {
        let path = location(client).ok_or("Missing home folder")?;
        change(&path, client, &exe, enable).map_err(|e| format!("{}: {e}", client.label()))?;
        println!("{} hooks {}.", client.label(), if enable { "configured" } else { "removed" });
    }
    let _ = crate::win::call(crate::win::Call::ReloadActivity);
    if enable {
        println!("Review Codex hooks in Settings > Hooks or /hooks. Start a new Claude Code session if necessary.");
    }
    Ok(())
}

pub use local::{observe, Watcher};

fn connected(client: Client, config: &Path) -> bool {
    let (Ok(exe), Ok(bytes)) = (std::env::current_exe(), std::fs::read(config)) else { return false };
    let raw = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    serde_json::from_slice::<Value>(raw).is_ok_and(|doc| configured(client, &doc, &exe))
}

/// Only recognize an explicit command for this client in this installation.
/// The paired host and the original Pro share the same IPC receiver and data directory.
fn installations(exe: &Path) -> Vec<PathBuf> {
    let mut allowed = vec![exe.to_path_buf()];
    if let Some(dir) = exe.parent() {
        if let (Some(name), Some(root)) = (dir.file_name().and_then(|n| n.to_str()), dir.parent()) {
            if ["Pro", "Pro-Files", "Pro-Next"].iter().any(|n| name.eq_ignore_ascii_case(n)) && exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("smooth-pro.exe")) {
                for sibling in ["Pro", "Pro-Files", "Pro-Next"] {
                    allowed.push(root.join(sibling).join("smooth-pro.exe"));
                }
            }
        }
    }
    allowed
}
fn configured(client: Client, doc: &Value, exe: &Path) -> bool {
    let normalize = |s: &str| s.trim().replace('\\', "/").to_ascii_lowercase();
    let commands: Vec<_> = installations(exe).iter().filter_map(|p| command(p, client).ok()).map(|c| normalize(&c)).collect();
    uses(doc, client, |s| commands.contains(&normalize(s)))
}

fn uses(doc: &Value, client: Client, is_bridge: impl Fn(&str) -> bool) -> bool {
    let matches = |item: &Value| {
        if item["enabled"] == false || item["type"].as_str().is_some_and(|t| t != "command") {
            return false;
        }
        item["command"].as_str().is_some_and(&is_bridge)
    };
    if doc["disableAllHooks"] == true {
        return false;
    }
    if client == Client::Antigravity {
        let group = &doc["smooth-pro-activity"];
        return group["enabled"] != false && group["Stop"].as_array().is_some_and(|items| items.iter().any(matches));
    }
    doc["hooks"]["UserPromptSubmit"].as_array().is_some_and(|groups| groups.iter().any(|g| g["enabled"] != false && g["hooks"].as_array().is_some_and(|items| items.iter().any(matches))))
}

#[test]
fn updating_configuration_is_reversible_and_preserves_other_hooks() {
    let src = json!({"other":true,"hooks":{"PreToolUse":[{"matcher":"Read","hooks":[{"type":"command","command":"my-command"}]}]}});
    for client in [Client::Claude, Client::Codex, Client::Antigravity] {
        let mut obj = src.clone();
        merge(&mut obj, client, "smooth-pro.exe --ai-hook demo", true).unwrap();
        let snapshot = obj.clone();
        merge(&mut obj, client, "smooth-pro.exe --ai-hook demo", true).unwrap();
        assert_eq!(obj, snapshot);
        merge(&mut obj, client, "smooth-pro.exe --ai-hook demo", false).unwrap();
        assert_eq!(obj, src);
    }
}

#[test]
fn only_matching_active_hooks_of_the_installed_pair_are_accepted() {
    let exe = Path::new(r"G:\Tools\Smooth\Pro-Files\smooth-pro.exe");
    let doc = |cmd: &str| json!({"hooks":{"UserPromptSubmit":[{"hooks":[{"type":"command","command":cmd}]}]}});
    let command = "G:/Tools/Smooth/Pro/smooth-pro.exe --ai-hook codex";
    let mut good = doc(command);
    assert!(configured(Client::Codex, &good, exe));
    good["disableAllHooks"] = json!(true);
    assert!(!configured(Client::Codex, &good, exe));
    for wrong in [
        "D:/Other/Pro/smooth-pro.exe --ai-hook codex",
        "G:/Tools/Smooth/Pro/smooth-pro.exe --ai-hook claude",
        "cmd.exe /c G:/Tools/Smooth/Pro/smooth-pro.exe --ai-hook codex",
        "G:/Tools/Smooth/Pro/smooth-pro.exe --ai-hook codex && something",
    ] {
        assert!(!configured(Client::Codex, &doc(wrong), exe));
    }
    let mut ag = json!({"smooth-pro-activity":{"enabled":true,"Stop":[{"command":"\"G:\\Tools\\Smooth\\Pro\\smooth-pro.exe\" --ai-hook antigravity"}]}});
    assert!(configured(Client::Antigravity, &ag, exe));
    ag["smooth-pro-activity"]["enabled"] = json!(false);
    assert!(!configured(Client::Antigravity, &ag, exe));
}
