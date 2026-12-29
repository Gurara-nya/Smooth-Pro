"""Work center regression using temporary client metadata and the real host. Run on a private desktop."""
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time


def run(binary, scenario):
    with tempfile.TemporaryDirectory(prefix="SmoothAI-") as temp:
        root = Path(temp)
        pro, linked = [root / name / "smooth-pro.exe" for name in ["Pro", "Pro-Files"]]
        for product in (pro, linked):
            product.parent.mkdir()
            shutil.copyfile(binary, product)
        home, cfg, claude = root / "home", root / "profile/.codex", root / "profile/.claude"
        for d in (home, cfg, claude / "sessions"):
            d.mkdir(parents=True)
        env = dict(os.environ, USERPROFILE=str(root / "profile"), SMOOTH_PRO_HOME=str(home),
                   SMOOTH_SCREEN="1", CODEX_HOME=str(cfg), CLAUDE_CONFIG_DIR=str(claude))
        env.pop("SMOOTH_TEST", None)
        (home / "config.toml").write_text(
            '[general]\nwelcomed=true\n[home]\nnotifications=false\n[alerts]\ncodes=false\nin_pill=false\n'
            '[feeds]\nclipboard=false\n[ai]\nactivity_codex=true\nactivity_claude=true\nactivity_antigravity=true\n'
            'codex=false\nclaude=false\nt3=false\nantigravity_quota=false\n')
        def cmd(exe, *args, data=b""):
            return subprocess.run([exe, *args], cwd=root, env=env, capture_output=True, input=data,
                                  timeout=8, check=True).stdout.decode(errors="replace")
        def wait(expected, timeout=8):
            until = time.monotonic() + timeout
            while time.monotonic() < until:
                last = cmd(linked, "--ai-status")
                if all(e in last for e in expected):
                    print(scenario, last.splitlines()[0], flush=True)
                    return
                if app.poll() is not None:
                    break
                time.sleep(.15)
            raise AssertionError((scenario, expected, last, app.poll()))
        def connect():
            # No executable is run from these fixtures. They model each client's consent marker.
            source = pro if scenario in ("pair","reconnect") else linked
            cmd(source, "--connect-ai")
        if scenario != "late":
            connect()
        if scenario == "reconnect":
            files=[cfg/"hooks.json",claude/"settings.json",root/"profile/.gemini/config/hooks.json"]
            original=[p.read_bytes() for p in files]
            cmd(linked,"--connect-ai")
            assert original==[p.read_bytes() for p in files], "Do not duplicate paired hooks"
            cmd(linked,"--disconnect-ai")
            assert all(b"--ai-hook" not in p.read_bytes() for p in files)
            print("reconnect preserves the shared configuration, disconnect removes only our hooks")
            return
        c = sqlite3.connect(cfg / "thread_history_1.sqlite")
        d = sqlite3.connect(cfg / "state_5.sqlite")
        c.executescript("""
        CREATE TABLE thread_turns(thread_id TEXT,turn_id TEXT,status TEXT,started_at INTEGER,completed_at INTEGER);
        CREATE TABLE thread_items(thread_id TEXT,turn_id TEXT,rollout_ordinal INTEGER,created_at_ms INTEGER);
        """)
        d.executescript("""
        CREATE TABLE threads(id TEXT PRIMARY KEY,cwd TEXT,name TEXT,agent_nickname TEXT,project_id TEXT);
        CREATE TABLE projects(id TEXT PRIMARY KEY,name TEXT);
        CREATE TABLE thread_spawn_edges(parent_thread_id TEXT,child_thread_id TEXT);
        INSERT INTO threads VALUES('root','D:/Test','Root',NULL,NULL);
        INSERT INTO threads VALUES('child','D:/Test','Sub','Agent',NULL);
        INSERT INTO thread_spawn_edges VALUES('root','child');
        """)
        d.close()
        now = int(time.time())
        c.execute("INSERT INTO thread_turns VALUES('root','live','inProgress',?,NULL)", (now-5400,))
        c.execute("INSERT INTO thread_items VALUES('root','live',1,?)", (now*1000,))
        if scenario == "busy":
            c.executemany("INSERT INTO thread_turns VALUES(?,?,'completed',?,?)",
                          [(str(i),str(i),now-3000,now-2000) for i in range(320)])
        c.commit()
        app = subprocess.Popen([linked, "--try"], env=env, cwd=root,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            if scenario == "late":
                wait(["conversations=0", "Codex: metadata=false"])
                time.sleep(.75)
                # An externally restored hook file has no reload signal.
                path = linked.as_posix()
                h = {"type":"command","command":f'"{path}" --ai-hook codex' if " " in path else f'{path} --ai-hook codex'}
                (cfg/"hooks.json").write_text(json.dumps({"hooks":{"UserPromptSubmit":[{"hooks":[h]}]}}), encoding="utf-8-sig")
            wait(["projects=1 conversations=1 tasks=0", "Codex: metadata=true"], 12)
            claude_metadata="false" if scenario=="late" else "true"
            if scenario == "refresh":
                body={"session_id":"hook-only","turn_id":"once","hook_event_name":"UserPromptSubmit"}
                cmd(pro,"--ai-hook","claude",data=json.dumps(body).encode())
                wait(["conversations=2 tasks=0", "Claude Code: metadata=true hook_seen=true"])
                cmd(linked,"--refresh-activity")
                time.sleep(.75)
                wait(["conversations=2 tasks=0", "Claude Code: metadata=true hook_seen=true"])
                print("Manual refresh kept the hook-only session")
                return
            c.execute("INSERT INTO thread_turns VALUES('child','child-live','inProgress',?,NULL)",(int(time.time()),))
            c.commit()
            wait(["conversations=1 tasks=1","Codex: metadata=true hook_seen=false live=1",f"Claude Code: metadata={claude_metadata} hook_seen=false live=0"])
            c.execute("UPDATE thread_turns SET status='completed',completed_at=? WHERE turn_id='live'",(int(time.time()),))
            c.commit()
            time.sleep(2)
            wait(["conversations=1 tasks=1","Codex: metadata=true hook_seen=false live=1",f"Claude Code: metadata={claude_metadata} hook_seen=false live=0"])
            c.execute("UPDATE thread_turns SET status='completed',completed_at=? WHERE turn_id='child-live'",(int(time.time()),))
            c.commit()
            wait(["conversations=0 tasks=0"])
            # A clean startup for a new chat in the same session. The signal and the index count as one.
            def emit(kind):
                cmd(pro, "--ai-hook", "codex", data=json.dumps({"session_id":"root","turn_id":"next","cwd":"D:/Test","hook_event_name":kind}).encode())
            emit("UserPromptSubmit")
            c.execute("INSERT INTO thread_turns VALUES('root','next','inProgress',?,NULL)",(int(time.time()),))
            c.commit()
            wait(["conversations=1 tasks=0", "Codex: metadata=true hook_seen=true"])
            emit("Stop")
            c.execute("UPDATE thread_turns SET status='completed',completed_at=? WHERE turn_id='next'",(int(time.time()),))
            c.commit()
            wait(["conversations=0 tasks=0"])
        finally:
            c.close()
            if app.poll() is None:
                cmd(linked,"--quit")
                assert app.wait(10)==0


if __name__=="__main__":
    for test in sys.argv[2:] or ["pair","busy","late","refresh","reconnect"]:
        run(Path(sys.argv[1]).resolve(strict=True),test)
