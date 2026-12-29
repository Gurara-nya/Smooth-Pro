//! Smooth Files publishes *references*. No incoming message has an operation, executable
//! or command line. Only an explicit action in our own UI can open the other program.
use std::path::{Path, PathBuf};

pub const PACKET: usize = 0x53464c31; // SFL1, a UTF-8 JSON array of absolute Windows drive paths.
pub const MAX_BYTES: u32 = 128 * 1024;

pub fn label() -> &'static str {
    crate::shelf::lang("在 Smooth Files 中定位", "Show in Smooth Files")
}

fn local(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
        && s.len() <= 32767
        && !s.chars().any(char::is_control)
        && !s[2..].contains([':', '/', '"', '|', '<', '>', '*', '?'])
        && !s[3..].split('\\').any(|part| matches!(part, "." | "..") || part.ends_with(['.', ' ']))
}

pub fn decode(bytes: &[u8]) -> Option<Vec<String>> {
    if bytes.len() > MAX_BYTES as usize {
        return None;
    }
    let paths: Vec<String> = serde_json::from_slice(bytes).ok()?;
    ((1..=256).contains(&paths.len()) && paths.iter().all(|p| local(p))).then_some(paths)
}

fn destination(pro: &Path, configured: Option<PathBuf>) -> Option<PathBuf> {
    // Only the two installed siblings or the user's explicit override, never the work
    // directory, a file beside the selected item, PATH, or a value from the packet.
    let exe = match configured {
        Some(path) => path,
        None => pro.parent()?.parent()?.parent()?.join(r"Smooth Files\App\smooth-files.exe"),
    };
    (exe.is_absolute() && exe.file_name()?.eq_ignore_ascii_case("smooth-files.exe")).then_some(exe)
}

fn command(exe: PathBuf, target: Option<&str>) -> Option<std::process::Command> {
    let mut cmd = std::process::Command::new(&exe);
    cmd.current_dir(exe.parent()?);
    if let Some(path) = target {
        if !Path::new(path).is_absolute() || path.chars().any(char::is_control) {
            return None;
        }
        cmd.arg("--select").arg(path);
    }
    Some(cmd)
}

pub fn open(link: &crate::jobs::Link, target: Option<String>) {
    let link = link.clone();
    smooth_platform::util::thread("smooth-files", move || {
        let fail = || link.send(crate::jobs::Msg::FilesUnavailable);
        let Some(exe) = std::env::current_exe().ok().and_then(|pro| destination(&pro, std::env::var_os("SMOOTH_FILES_EXE").map(Into::into))) else { return fail() };
        if !exe.is_file() {
            return fail();
        }
        if target.as_deref().is_some_and(|p| !Path::new(p).exists()) {
            link.send(crate::jobs::Msg::FilesMissing);
            return;
        }
        if command(exe, target.as_deref()).and_then(|mut cmd| cmd.spawn().ok()).is_none() {
            fail();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_must_be_bounded_and_all_local() {
        let paths = [r"G:\项目\a & b.txt", r"C:\"];
        assert_eq!(decode(&serde_json::to_vec(&paths).unwrap()).unwrap(), paths);
        for rejected in [r"..\tmp", r"C:relative", r"C:\a\..\b", r"\\?\C:\x", r"\\host\file", r"C:\foo:stream", "C:\\foo\0bar"] {
            assert!(decode(&serde_json::to_vec(&[paths[0], rejected]).unwrap()).is_none());
        }
        assert!(decode(b"[]").is_none());
        assert!(decode(&serde_json::to_vec(&vec![paths[0]; 257]).unwrap()).is_none());
    }

    #[test]
    fn a_path_is_one_literal_argument_to_a_known_program() {
        let pro = Path::new(r"G:\Tools\Smooth\Pro\smooth-pro.exe");
        let exe = destination(pro, None).unwrap();
        assert_eq!(exe, Path::new(r"G:\Tools\Smooth Files\App\smooth-files.exe"));
        assert!(destination(pro, Some("smooth-files.exe".into())).is_none());
        assert!(destination(pro, Some(r"G:\elsewhere\another.exe".into())).is_none());
        let path = r"G:\项目\A & B's #1.pdf";
        let cmd = command(exe.clone(), Some(path)).unwrap();
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--select", path]);
        assert!(command(exe, Some("--install")).is_none());
    }
}
