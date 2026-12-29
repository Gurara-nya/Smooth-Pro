//! Everything 1.4+ local Unicode IPC. Wire format documented by voidtools in
//! ipc/everything_ipc.h (QUERY2W / LIST2). The worker owns its reply window.
//! No executable, DLL, HTTP endpoint or modification of Everything's settings.
use super::Hit;
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::sync::{
    atomic::{AtomicU32, Ordering},
    OnceLock,
};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("SmoothProEverythingReply");
const QUERY2W: usize = 18;
const FULL_PATH: u32 = 4;
const LIMIT: u32 = 96;
const MAX_BYTES: usize = 1024 * 1024;
const READY: usize = 401;
static NEXT: AtomicU32 = AtomicU32::new(0x53500000);
thread_local! {
    static EXPECT:Cell<(usize,u32)> = const {Cell::new((0,0))};
    static ANSWER:RefCell<Option<Vec<u8>>> = const {RefCell::new(None)};
}

fn process(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
    }
    pid
}

unsafe extern "system" fn receive(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg != WM_COPYDATA {
            return DefWindowProcW(h, msg, w, l);
        }
        if l.0 == 0 {
            return LRESULT(0);
        }
        let c = &*(l.0 as *const COPYDATASTRUCT);
        let (id, pid) = EXPECT.get();
        if pid == 0 || c.dwData != id || c.lpData.is_null() || !(20..=MAX_BYTES).contains(&(c.cbData as usize)) {
            return LRESULT(0);
        }
        if w.0 != 0 && process(HWND(w.0 as _)) != pid {
            return LRESULT(0);
        }
        let bytes = std::slice::from_raw_parts(c.lpData.cast::<u8>(), c.cbData as usize);
        ANSWER.replace(Some(bytes.to_vec()));
        LRESULT(1)
    }
}

struct Reply(HWND);
impl Reply {
    fn new() -> Option<Self> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            if !*REGISTERED.get_or_init(|| RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(receive), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() }) != 0) {
                return None;
            }
            let h = CreateWindowExW(Default::default(), CLASS, PCWSTR::null(), Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None).ok()?;
            Some(Self(h))
        }
    }
}
impl Drop for Reply {
    fn drop(&mut self) {
        EXPECT.set((0, 0));
        ANSWER.take();
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

fn send(h: HWND, msg: u32, w: usize, l: isize) -> bool {
    let mut result = 0;
    unsafe { SendMessageTimeoutW(h, msg, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 120, Some(&mut result)).0 != 0 && result != 0 }
}

/// None means unavailable or invalid, Some(empty) is a real empty answer.
/// Invoke only from a file worker. Do not send ordinary searches as Everything commands.
pub fn search(query: &str, advanced: bool, max: usize, current: impl Fn() -> bool) -> Option<Vec<Hit>> {
    let text = if advanced { query.trim().to_owned() } else { literal(query) };
    if text.is_empty() || text.len() > 2048 || text.contains('\0') || max == 0 {
        return Some(Vec::new());
    }
    let server = unsafe { FindWindowW(w!("EVERYTHING_TASKBAR_NOTIFICATION"), PCWSTR::null()) }.ok()?;
    let pid = process(server);
    let path = crate::util::process_path(pid)?;
    let exe = Path::new(&path).file_name()?.to_str()?;
    if !exe.eq_ignore_ascii_case("everything.exe") && !exe.eq_ignore_ascii_case("everything64.exe") {
        return None;
    }
    if !current() || !send(server, WM_USER, READY, 0) {
        return None;
    }
    let window = Reply::new()?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let reply_hwnd = window.0;
    let mut request = Vec::<u8>::with_capacity(30 + text.len() * 2);
    // Only the low 32 bits of HWND travel in this protocol, also on x64.
    for n in [reply_hwnd.0 as u32, id, 0, 0, LIMIT, FULL_PATH, 1] {
        request.extend_from_slice(&n.to_le_bytes());
    }
    for unit in text.encode_utf16().chain([0]) {
        request.extend_from_slice(&unit.to_le_bytes());
    }
    let data = COPYDATASTRUCT { dwData: QUERY2W, cbData: request.len() as u32, lpData: request.as_mut_ptr().cast() };
    EXPECT.set((id as usize, pid));
    let until = Instant::now() + Duration::from_millis(450);
    if !send(server, WM_COPYDATA, reply_hwnd.0 as usize, &data as *const _ as isize) {
        return None;
    }
    while current() && Instant::now() < until {
        // PeekMessage dispatches sent messages (including the reply). A short
        // bounded wait lets a superseding keystroke cancel a slow query.
        unsafe {
            let _ = PeekMessageW(&mut MSG::default(), Some(window.0), 0, 0, PM_NOREMOVE);
        }
        if let Some(bytes) = ANSWER.take() {
            return parse(&bytes, advanced, max);
        }
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(None, 30, QS_SENDMESSAGE, MWMO_INPUTAVAILABLE);
        }
    }
    None
}

fn literal(text: &str) -> String {
    text.split_whitespace().map(|s| s.replace('"', "")).filter(|s| !s.is_empty()).map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(" ")
}

fn parse(bytes: &[u8], advanced: bool, max: usize) -> Option<Vec<Hit>> {
    let word = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?));
    let count = word(4)?;
    if count > LIMIT || count > word(0)? || word(8)? != 0 || word(12)? != FULL_PATH {
        return None;
    }
    let table = 20 + 8 * count as usize;
    if table > bytes.len() {
        return None;
    }
    let mut hits = Vec::new();
    for i in 0..count as usize {
        let flags = word(20 + 8 * i)?;
        let at = word(24 + 8 * i)? as usize;
        if at < table {
            return None;
        }
        let len = word(at)? as usize;
        if len > 32767 {
            return None;
        }
        let start = at + 4;
        let end = start + len * 2;
        if bytes.get(end..end + 2)? != [0, 0] {
            return None;
        }
        let units = bytes.get(start..end)?.as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect::<Vec<_>>();
        let Ok(path) = String::from_utf16(&units) else { continue };
        // Results are passed to shell open/preview. Accept only ordinary absolute local paths.
        let p = Path::new(&path);
        if path.contains('\0') || !p.is_absolute() || !matches!(p.components().next(),Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(),std::path::Prefix::Disk(_))) {
            continue;
        }
        if !advanced && super::OF_NO_USE.iter().any(|x| path.contains(x)) {
            continue;
        }
        let Some(name) = p.file_name().and_then(|s| s.to_str()) else { continue };
        hits.push(Hit { name: name.to_string(), path, folder: flags & 3 != 0 });
        if hits.len() >= max {
            break;
        }
    }
    Some(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_keywords_are_literal() {
        assert_eq!(literal("  会议  记录.pdf "), "\"会议\" \"记录.pdf\"");
        assert_eq!(literal("ext:doc | 音乐"), "\"ext:doc\" \"|\" \"音乐\"");
    }
    fn answer(path: &str) -> Vec<u8> {
        let text = path.encode_utf16().collect::<Vec<_>>();
        let mut b = [1u32, 1, 0, FULL_PATH, 1, 1, 28, text.len() as u32].into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>();
        b.extend(text.into_iter().chain([0]).flat_map(u16::to_le_bytes));
        b
    }
    #[test]
    fn validates_reply_before_using_paths() {
        let mut b = answer(r"D:\图纸\测试 🚀");
        let h = parse(&b, false, 8).unwrap();
        assert_eq!(h[0].name, "测试 🚀");
        assert!(h[0].folder);
        for n in 0..b.len() {
            assert_eq!(parse(&b[..n], false, 8), None);
        }
        b[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(parse(&b, false, 8), None);
        for path in [r"\\server\share\doc", "https://example.com", "relative.txt", r"C:\AppData\cache.txt"] {
            assert!(parse(&answer(path), false, 8).unwrap().is_empty());
        }
    }
    #[test]
    #[ignore = "Requires the local Everything desktop index"]
    fn running_index_finds_this_checkout() {
        let t = Instant::now();
        let v = search("smooth-pro.exe", false, 32, || true).expect("Everything IPC did not answer");
        eprintln!("Everything: {} matches in {:?}", v.len(), t.elapsed());
        assert!(v.iter().any(|h| h.name.eq_ignore_ascii_case("smooth-pro.exe") && !h.folder));
    }
}
