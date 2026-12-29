"""Build a self-contained Windows distribution from a clean checkout. Python 3.11+."""
import hashlib
import sys
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
os.chdir(ROOT)


def output(*args):
    return subprocess.check_output(args, encoding="utf-8").strip()


def run(*args):
    subprocess.run(args, check=True)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def archive(tree, dest):
    with zipfile.ZipFile(dest, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
        for path in sorted(tree.rglob("*")):
            if path.is_file():
                z.write(path, path.relative_to(tree))
    with zipfile.ZipFile(dest) as z:
        if z.testzip() is not None:
            raise RuntimeError(f"archive verification failed: {dest}")


SCOPE = ("crates", "Cargo.toml", "Cargo.lock", "tools", "LICENSE", "README.md", "README.upstream.md", "rustfmt.toml", "CHANGELOG.md", "docs/DESIGN.md")


def working_sources():
    tracked = subprocess.check_output(["git", "ls-files", "-z", "--", *SCOPE]).decode().split("\0")
    extra = subprocess.check_output(["git", "ls-files", "-zo", "--exclude-standard", "--", *SCOPE]).decode().split("\0")
    paths = [*tracked, *(p for p in extra if Path(p).suffix in (".rs", ".py"))]
    data = {}
    for name in sorted(set(paths)):
        if name and Path(name).is_file():
            if not Path(name).resolve().is_relative_to(ROOT):
                raise RuntimeError(f"Unexpected source path {name}")
            data[name] = Path(name).read_bytes()
    return data


def package():
    working = "--working-tree" in sys.argv[1:]
    if not working and output("git","status","--porcelain"):
        raise SystemExit("Commit changes or use --working-tree to package local edits without changing Git.")
    commit = output("git","rev-parse","HEAD")
    ident = f"Git {commit}"
    if working:
        contents = working_sources()
        tree = hashlib.sha256()
        for n, b in sorted(contents.items()):
            tree.update(n.encode() + b"\0" + hashlib.sha256(b).digest())
        ident = f"Working sources SHA-256 {tree.hexdigest()}\nBase commit {commit}"
    if "host: x86_64-pc-windows-msvc" not in output("rustc", "-vV"):
        raise SystemExit("Use an x64 MSVC Rust toolchain.")
    meta = json.loads(output("cargo", "metadata", "--locked", "--format-version=1"))
    packages = meta["packages"]
    version = next(p["version"] for p in packages if p["name"] == "smooth-shell")
    name = f"Smooth-Pro-{version}-win-x64"
    out = ROOT / "out"
    out.mkdir(exist_ok=True)
    run("cargo", "fmt", "--all", "--check")
    run("cargo", "clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings")
    run("cargo", "test", "--workspace", "--locked")
    paths = [(Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")), "cargo"),
             (Path(os.environ.get("RUSTUP_HOME", Path.home() / ".rustup")), "rust"), (ROOT, "smooth-pro")]
    flags = "\x1f".join(f"--remap-path-prefix={p}={label}" for p, label in paths)
    subprocess.run(["cargo", "build", "--profile", "dist", "--locked", "-p", "smooth-shell"],
                   check=True, env=dict(os.environ, CARGO_ENCODED_RUSTFLAGS=flags))
    exe = Path(meta["target_directory"]) / "dist" / "smooth-pro.exe"
    if output(exe, "--version") != f"Smooth Pro {version}":
        raise RuntimeError("Version mismatch")
    with tempfile.TemporaryDirectory(dir=out) as stage:
        stage = Path(stage)
        src = stage / "src"
        dest = stage / "package"
        dest.mkdir()
        if working:
            if working_sources() != contents:
                raise RuntimeError("Sources changed during build")
            for rel, data in contents.items():
                path = src / rel
                path.parent.mkdir(exist_ok=True,parents=True)
                path.write_bytes(data)
        else:
            tracked = stage / "tracked.zip"
            run("git","archive","--format=zip","-o",tracked,commit,*SCOPE)
            with zipfile.ZipFile(tracked) as z:
                z.extractall(src)
        vendor = src / "vendor"
        # Use a relative path in Cargo config so the archive can be moved.
        cfg = subprocess.check_output(["cargo", "vendor", "--locked", "--offline", "--versioned-dirs", "vendor"], cwd=src)
        (src / ".cargo").mkdir()
        (src / ".cargo/config.toml").write_bytes(cfg)
        subprocess.run(["cargo", "metadata", "--offline", "--locked", "--format-version=1"],
                       cwd=src, check=True, stdout=subprocess.DEVNULL)
        archive(src, dest / "source.zip")
        for file in (exe, ROOT / "LICENSE", ROOT / "README.md"):
            shutil.copyfile(file, dest / file.name)
        for n, action in enumerate(("preview", "try", "quit", "restore"), start=1):
            cmd = f'@echo off\r\nstart "" "%~dp0smooth-pro.exe" --{action}\r\n'
            (dest / f"{n:02d}-{action.title()}.cmd").write_bytes(cmd.encode("ascii"))
        (dest / "05-Bar-Preview.cmd").write_bytes(b'@echo off\r\nstart "" "%~dp0smooth-pro.exe" --preview-bar\r\n')
        (dest / "06-File-Shelf.cmd").write_bytes(b'@echo off\r\nstart "" "%~dp0smooth-pro.exe" --shelf\r\n')
        for filename, option in (("07-Connect-AI", "connect-ai"), ("08-Disconnect-AI", "disconnect-ai"), ("09-AI-Status", "ai-status")):
            content = f'@echo off\r\n"%~dp0smooth-pro.exe" --{option}\r\npause\r\n'
            (dest / f"{filename}.cmd").write_bytes(content.encode("ascii"))
        info = [f"Smooth Pro {version}", ident, output("rustc", "--version"), output("cargo", "--version"),
                "cargo build --profile dist --locked -p smooth-shell", "", "Sources and licences in source.zip", ""]
        for p in packages:
            folder = "vendor/" + p["name"] + "-" + p["version"] if p["source"] else Path(p["manifest_path"]).parent.relative_to(ROOT).as_posix()
            info.append(f'{folder}    {p["license"]}')
        (dest / "THIRD-PARTY.txt").write_text("\n".join(info) + "\n", encoding="utf-8")
        sums = "".join(f"{digest(p)}  {p.name}\n" for p in sorted(dest.iterdir()))
        (dest / "SHA256SUMS.txt").write_text(sums, encoding="ascii")
        result = out / (name + ".zip")
        archive(dest, stage / result.name)
        (stage / result.name).replace(result)
        result.with_suffix(".zip.sha256").write_text(f"{digest(result)}  {result.name}\n", encoding="ascii")
        print(result)


if __name__ == "__main__":
    package()
