//! Read only the official CLI's non-interactive usage command. Never call a
//! prompt, access credentials or launch a login flow. No HTTP implementation.
use crate::jobs::{Link, Msg};
use smooth_core::usage::{self, Plan};
use smooth_platform::util;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Loading,
    Ready,
    Unsupported,
    Unavailable,
}

#[derive(Default)]
pub struct Quota {
    pub state: Status,
    pub generation: u64,
    pub attempted: Option<Instant>,
}
impl Quota {
    pub fn due(&self, manual: bool) -> bool {
        self.state != Status::Loading && self.attempted.is_none_or(|t| t.elapsed() >= Duration::from_secs(if manual { 60 } else { 600 }))
    }
    pub fn start(&mut self, link: &Link, manual: bool) {
        if !self.due(manual) {
            return;
        }
        self.attempted = Some(Instant::now());
        self.state = Status::Loading;
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let link = link.clone();
        util::thread("agy-usage", move || link.send(Msg::Agy(generation, read())));
    }
    pub fn stop(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.state = Status::Idle;
    }
    pub fn label(&self, zh: bool) -> &'static str {
        match (self.state, zh) {
            (Status::Loading, true) => "正在查询 CLI 当前账号…",
            (Status::Ready, true) => "已更新 · 手动刷新间隔 1 分钟",
            (Status::Unsupported, true) => "需要支持 usage --json 的官方 agy",
            (Status::Unavailable, true) => "暂时无法读取，请检查 CLI 登录或网络",
            (Status::Idle, true) => "打开额度面板时检查",
            (Status::Loading, _) => "Checking CLI account…",
            (Status::Ready, _) => "Updated · refresh once a minute",
            (Status::Unsupported, _) => "Install agy with usage --json support",
            (Status::Unavailable, _) => "Unavailable. Check CLI sign-in or connection.",
            (Status::Idle, _) => "Checked when the panel opens",
        }
    }
}

// The official CLI updates itself in place. Verify the embedded signature and
// the actual signing leaf, not the package version, filename or display text.
// No UI and no certificate downloads. Runs only on the existing quota worker.
fn google_cli(path: &Path) -> bool {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Security::{Cryptography::*, WinTrust::*};
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    let name = HSTRING::from(path.as_os_str());
    let mut file = WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(name.as_ptr()), ..Default::default() };
    let mut trust = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    unsafe {
        let verified = WinVerifyTrustEx(HWND::default(), &mut action, &mut trust) == 0;
        let publisher = || -> Option<bool> {
            let data = WTHelperProvDataFromStateData(trust.hWVTStateData);
            if data.is_null() {
                return None;
            }
            let signer = WTHelperGetProvSignerFromChain(data, 0, false, 0);
            if signer.is_null() {
                return None;
            }
            let leaf = WTHelperGetProvCertFromChain(signer, 0).as_ref()?.pCert;
            if leaf.is_null() {
                return None;
            }
            let matches = |oid: windows::core::PCSTR| {
                let mut buf = [0u16; 128];
                let n = CertGetNameStringW(leaf, CERT_NAME_ATTR_TYPE, 0, Some(oid.as_ptr().cast()), Some(&mut buf)) as usize;
                n > 1 && n <= buf.len() && buf[..n - 1].iter().copied().eq("Google LLC".encode_utf16())
            };
            Some(matches(szOID_COMMON_NAME) && matches(szOID_ORGANIZATION_NAME))
        };
        let ok = verified && !trust.hWVTStateData.is_invalid() && publisher() == Some(true);
        trust.dwStateAction = WTD_STATEACTION_CLOSE;
        let _ = WinVerifyTrustEx(HWND::default(), &mut action, &mut trust);
        ok
    }
}

fn run(path: &Path, args: &[&str], timeout: u64) -> Option<String> {
    // agy 1.6.5 prints successful help to stderr. Merge that stream
    // only for the capability probe, never for the quota JSON.
    let (out, writer) = std::io::pipe().ok()?;
    let err = if args == ["help", "usage"] { Stdio::from(writer.try_clone().ok()?) } else { Stdio::null() };
    let mut p = Command::new(path).current_dir(path.parent()?).args(args).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::null()).stderr(err).stdout(writer).spawn().ok()?;
    let (tx, rx) = std::sync::mpsc::channel();
    util::thread("agy-output", move || {
        let mut s = String::new();
        if out.take(256 * 1024).read_to_string(&mut s).is_ok() {
            let _ = tx.send(s);
        }
    });
    let start = Instant::now();
    loop {
        match p.try_wait() {
            Ok(Some(code)) => return code.success().then(|| rx.recv_timeout(Duration::from_secs(1)).ok()).flatten(),
            Ok(None) if start.elapsed() < Duration::from_secs(timeout) => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = p.kill();
                let _ = p.wait();
                return None;
            }
        }
    }
}
fn supported(path: &Path) -> bool {
    google_cli(path) && run(path, &["help", "usage"], 6).is_some_and(|help| help.contains("usage") && help.contains("--json"))
}
fn read() -> Result<Plan, Status> {
    let private = util::data_dir().join(r"quota\agy.exe");
    let installed = std::env::var_os("LOCALAPPDATA").map(|s| PathBuf::from(s).join(r"agy\bin\agy.exe"));
    let path = [Some(private), installed].into_iter().flatten().find(|p| supported(p)).ok_or(Status::Unsupported)?;
    let json = run(&path, &["usage", "--json"], 25).ok_or(Status::Unavailable)?;
    usage::antigravity(&json, util::now()).ok_or(Status::Unavailable)
}
pub fn merge(plans: &mut Vec<Plan>, p: Option<Plan>) {
    plans.retain(|p| p.id != usage::AGY_ID);
    if let Some(plan) = p {
        let pos = plans.iter().take_while(|p| matches!(p.id.as_str(), "codex" | "claude")).count();
        plans.insert(pos, plan);
    }
}
#[test]
fn hovering_does_not_bypass_the_automatic_cache() {
    let mut state = Quota { state: Status::Ready, generation: 7, attempted: Some(Instant::now() - Duration::from_secs(65)) };
    assert!(!state.due(false) && state.due(true));
    state.attempted = Some(Instant::now() - Duration::from_secs(602));
    assert!(state.due(false));
    state.state = Status::Loading;
    assert!(!state.due(false) && !state.due(true));
}
#[test]
fn disabling_invalidates_late_results() {
    let mut state = Quota { state: Status::Loading, generation: 7, attempted: Some(Instant::now()) };
    state.stop();
    assert_eq!(state.generation, 8);
    assert_eq!(state.state, Status::Idle);
}

#[test]
#[ignore = "Verify the installed helper and its local usage help. No account query."]
fn installed_google_publisher() {
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join(r"Smooth Pro\quota\agy.exe");
    assert!(supported(&p));
    assert!(!google_cli(&std::env::current_exe().unwrap()));
    assert!(!google_cli(Path::new("agy.exe")));
}

#[test]
#[ignore = "Read-only integration with a signed CLI and a logged-in test machine"]
fn installed_quota_reader() {
    let plan = read().expect("official quota");
    assert!(!plan.windows.is_empty());
    eprintln!("Official CLI returned {} quota windows", plan.windows.len());
}
