"""Exercise the real file shelf with a disposable profile. Never signal the user's normal instance."""
import ctypes as c
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes as w


class CopyData(c.Structure):
    _fields_ = [('tag', c.c_size_t), ('size', w.DWORD), ('data', c.c_void_p)]


api = c.WinDLL("user32", use_last_error=True)
api.FindWindowW.argtypes = [w.LPCWSTR, w.LPCWSTR]
api.FindWindowW.restype = w.HWND
api.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(c.c_size_t)]
api.SendMessageTimeoutW.restype = w.LPARAM
api.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]


def send(hwnd, body, tag=0x53464C31):
    blob = c.create_string_buffer(body)
    packet = CopyData(tag, len(body), c.addressof(blob))
    result = c.c_size_t()
    assert api.SendMessageTimeoutW(hwnd, 0x4a, 0, c.addressof(packet), 0x22, 1500, c.byref(result)), 'timeout'
    return result.value


def wait_for(check):
    for _ in range(150):
        if result := check():
            return result
        time.sleep(.05)
    raise AssertionError("Expected state was never reached")


def exercise(pro, files=None):
    with tempfile.TemporaryDirectory(prefix="shelf-it-") as tmp:
        root = Path(tmp)
        home = root / "pro"
        home.mkdir()
        (home / "config.toml").write_text('[general]\nwelcomed=true\n[bar]\nhide="always"\n'
                                          '[look]\ntheme="light"\nspeed="snappy"\n[home]\nnotifications=false\n[alerts]\ncodes=false\nin_pill=false\n[feeds]\nclipboard=false\n')
        env = dict(os.environ, SMOOTH_PRO_HOME=str(home), SMOOTH_TEST="1", SMOOTH_SCREEN="1",
                   SMOOTH_PRO_EXE=str(pro), SMOOTH_FILES_HOME=str(root / "files"))
        a = root / "图稿 & #1.txt"
        a.write_text("immutable", encoding="utf8")
        b = root / "folder with spaces"
        b.mkdir()
        item = root / "final.txt"
        item.write_text("untouched")
        store = home / "shelf.json"
        process = subprocess.Popen([pro, "--try"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            host = wait_for(lambda: api.FindWindowW("SmoothProShellHost", str(home)))
            pid = w.DWORD()
            api.GetWindowThreadProcessId(host, c.byref(pid))
            assert pid.value == process.pid
            version = c.c_size_t()
            capability = api.RegisterWindowMessageW("SmoothPro.SmoothFiles.Shelf.v1")
            assert capability >= 0xc000
            assert api.SendMessageTimeoutW(host, capability, 0, 0, 0x22, 1500, c.byref(version))
            assert version.value == 0x53464C31, "A compatible receiver must advertise SFL1"
            look = home / "look.json"
            wait_for(look.exists)
            seen = json.loads(look.read_text(encoding="utf8"))
            assert (seen["dark"], seen["speed"]) == (False, "snappy"), seen
            def encode(paths):
                return json.dumps(paths, ensure_ascii=False).encode()
            for invalid in (b'', b'{', b'\xff', b'[]', b'0' * 131073,
                            encode([str(a), "bad"]), encode([str(a)] * 257),
                            encode([r"\\.\C:\x"]), encode([r"C:\a\..\b"]), encode(["C:\\x\nq"]),
                            encode([r"C:\abc:file"]), encode([r"\\server\share\test"])):
                assert send(host, invalid) == 0, invalid[:50]
            assert send(host, encode([str(a)]), tag=5) == 0
            assert not store.exists()
            assert send(host, encode([str(a), str(b), str(a).upper()])) == 1, "Pro did not accept a valid shelf packet"
            wait_for(lambda: store.exists() and json.loads(store.read_text(encoding="utf8")) == [str(a), str(b)])
            if files:
                def run(*args):
                    return subprocess.run([files, *args], env=env, timeout=5, capture_output=True).returncode
                assert run("--send-to-shelf", str(item), str(a)) == 0
                wait_for(lambda: json.loads(store.read_text(encoding="utf8")) == [str(a), str(b), str(item)])
                assert run("--send-to-shelf", str(item), "..\\relative") != 0
                assert run("--send-to-shelf") != 0
                assert run("--send-to-shelf", str(root / "missing")) != 0
                time.sleep(.4)
                assert json.loads(store.read_text(encoding="utf8")) == [str(a), str(b), str(item)]
        finally:
            subprocess.run([pro, "--quit"], env=env, timeout=12, check=True)
            assert process.wait(10) == 0
        if files:
            assert run("--send-to-shelf", str(a)) != 0, "An offline instance cannot acknowledge"
        assert a.read_text() == "immutable" and b.is_dir() and item.read_text() == "untouched"
        print("Real Windows shelf OK. Invalid batches rejected. Paths deduplicated. Files unchanged.",
              "Smooth Files client and offline behavior OK." if files else "Receiver only.")


if __name__ == "__main__":
    exercise(*[Path(x).resolve(strict=True) for x in sys.argv[1:]])
