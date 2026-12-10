#!/usr/bin/env python3
"""A stand-in for `claude` in the tests. It speaks the same JSON lines as Claude Code's print mode and plays the
steps of $HERSIR_SLIM_HOME/fake/scenario.json, one per turn and role. It never talks to a model."""
import json
import os
import queue
import subprocess
import sys
import threading
import time
import urllib.request
import uuid

argv = sys.argv[1:]


def arg(name):
    return argv[argv.index(name) + 1] if name in argv else None


HOME = os.environ.get("HERSIR_SLIM_HOME", ".")
DIR = os.path.join(HOME, "fake")
os.makedirs(DIR, exist_ok=True)
system = arg("--append-system-prompt") or ""
ROLE = next((r for r in ("Chief", "coordinator", "tester", "pentester") if f"You are the {r}" in system), "none").lower()
SESSION = arg("--resume") or arg("--session-id") or str(uuid.uuid4())


class TurnOver(Exception):
    """The turn ended with its result. Like Claude Code, the process stays for the next message until its input closes."""


def emit(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()


def log(entry):
    with open(os.path.join(DIR, "calls.jsonl"), "a") as f:
        f.write(json.dumps(entry) + "\n")


def git(*a, check=True):
    r = subprocess.run(["git", *a], capture_output=True, text=True)
    if check and r.returncode != 0:
        raise SystemExit(f"fake claude: git {' '.join(a)} failed: {r.stderr}")
    return r.stdout.strip()


def next_step():
    """The next step for this role, counted across runs in a file."""
    try:
        steps = json.load(open(os.path.join(DIR, "scenario.json"))).get(ROLE, [])
    except FileNotFoundError:
        steps = []
    counter = os.path.join(DIR, f"count-{ROLE}")
    n = int(open(counter).read()) if os.path.exists(counter) else 0
    open(counter, "w").write(str(n + 1))
    return (steps[n] if n < len(steps) else {}), n


def tool(name, args):
    """Calls one of the Chief's tools on the program under test, the way `hersir-slim mcp` would."""
    port = open(os.path.join(HOME, "port")).read().strip()
    token = open(os.path.join(HOME, "token")).read().strip()
    req = urllib.request.Request(f"http://127.0.0.1:{port}/api/tool/{name}", data=json.dumps(args).encode(),
                                 headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
    try:
        return json.load(urllib.request.urlopen(req, timeout=30)).get("text", "")
    except urllib.error.HTTPError as e:
        return "ERROR: " + json.load(e).get("error", "")


lines = queue.Queue()


def read_stdin():
    for line in sys.stdin:
        try:
            lines.put(json.loads(line))
        except json.JSONDecodeError:
            pass
    lines.put(None)


threading.Thread(target=read_stdin, daemon=True).start()


def finish(text, is_error=False, sub_agents=0):
    """Like Claude Code: the turn's own usage per turn, the per-model totals and the cost summed over the session."""
    usage = {"input_tokens": 100, "output_tokens": 20, "cache_read_input_tokens": 1000, "cache_creation_input_tokens": 0}
    totals = os.path.join(DIR, f"totals-{SESSION}.json")
    t = json.load(open(totals)) if os.path.exists(totals) else {"opus": 0, "haiku": 0, "cost": 0}
    t = {"opus": t["opus"] + 1, "haiku": t["haiku"] + sub_agents, "cost": t["cost"] + 0.011}
    json.dump(t, open(totals, "w"))
    models = {"fake-opus": {"inputTokens": 100 * t["opus"], "outputTokens": 20 * t["opus"], "cacheReadInputTokens": 1000 * t["opus"], "cacheCreationInputTokens": 0}}
    if t["haiku"]:
        models["fake-haiku"] = {"inputTokens": 40 * t["haiku"], "outputTokens": 5 * t["haiku"], "cacheReadInputTokens": 0, "cacheCreationInputTokens": 0}
    emit({"type": "result", "subtype": "error_during_execution" if is_error else "success", "is_error": is_error, "result": text,
          "session_id": SESSION, "usage": usage, "modelUsage": models, "total_cost_usd": t["cost"], "subagent_stats": {"spawned": sub_agents}})
    raise TurnOver()


def wait(seconds):
    """Sleeps, but hears an interrupt."""
    end = time.time() + seconds
    while time.time() < end:
        try:
            msg = lines.get(timeout=0.05)
        except queue.Empty:
            continue
        if msg and msg.get("type") == "control_request" and msg["request"].get("subtype") == "interrupt":
            finish("", is_error=True)


def say(text):
    """Text as Claude Code sends it: in pieces while it is written, then the whole block."""
    half = len(text) // 2
    for piece in (text[:half], text[half:]):
        if piece:
            emit({"type": "stream_event", "parent_tool_use_id": None, "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": piece}}})
    emit({"type": "assistant", "parent_tool_use_id": None, "message": {"content": [{"type": "text", "text": text}]}})


def turn(prompt):
    step, n = next_step()
    entry = {"role": ROLE, "n": n, "pid": os.getpid(), "argv": argv, "prompt": prompt, "session": SESSION, "resume": "--resume" in argv, "cwd": os.getcwd(),
             "env": {k: os.environ.get(k) for k in ("CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CONFIG_DIR", "HERSIR_SLIM_HOME")}, "tools": []}
    if step.get("lost"):
        log(entry)
        sys.stderr.write(f"No conversation found with session ID: {SESSION}\n")
        sys.exit(1)
    emit({"type": "system", "subtype": "init", "session_id": SESSION, "model": "fake-opus"})
    if step.get("error"):
        log(entry)
        finish(step["error"], is_error=True)
    if step.get("before"):
        say(step["before"])
    for i in range(step.get("sub_agents", 0)):
        emit({"type": "assistant", "parent_tool_use_id": None, "message": {"content": [{"type": "tool_use", "id": f"agent{i}", "name": "Agent", "input": {"description": f"part {i}"}}]}})
        emit({"type": "assistant", "parent_tool_use_id": f"agent{i}", "message": {"content": [{"type": "tool_use", "id": f"sub{i}", "name": "Bash", "input": {"command": "ls"}}]}})
    if step.get("child"):
        # Something the CLI started that outlives a polite interrupt: a test run, a server.
        import subprocess
        child = subprocess.Popen(["sleep", "300"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        open(os.path.join(DIR, "child.pid"), "w").write(str(child.pid))
    if step.get("sleep"):
        emit({"type": "assistant", "parent_tool_use_id": None, "message": {"content": [{"type": "tool_use", "id": "t-sleep", "name": "Bash", "input": {"command": "npm test"}}]}})
        wait(step["sleep"])
    for i in range(step.get("sub_agents", 0)):
        emit({"type": "user", "parent_tool_use_id": None, "message": {"content": [{"type": "tool_result", "tool_use_id": f"agent{i}"}]}})
    if step.get("ask_permission"):
        emit({"type": "control_request", "request_id": "perm-1", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": step["ask_permission"]},
                                                                                "permission_suggestions": [{"type": "addRules"}], "tool_use_id": "t-perm"}})
        while True:
            msg = lines.get()
            if msg is None:
                sys.exit(1)
            if msg.get("type") == "control_response":
                entry["permission"] = msg["response"]["response"]
                break
    for t in step.get("tools", []):
        emit({"type": "assistant", "parent_tool_use_id": None, "message": {"content": [{"type": "tool_use", "id": "t1", "name": "mcp__hersir-slim__" + t["name"], "input": t.get("args", {})}]}})
        result = tool(t["name"], t.get("args", {}))
        entry["tools"].append({"name": t["name"], "result": result})
        emit({"type": "user", "parent_tool_use_id": None, "message": {"content": [{"type": "tool_result", "tool_use_id": "t1"}]}})

    text = step.get("text")
    if ROLE == "coordinator":
        result = step.get("result", "finished")
        delivering = "The checks passed" in prompt
        branch = git("symbolic-ref", "--short", "-q", "HEAD", check=False)
        if result == "finished" and not delivering and not step.get("no_commit"):
            want = step.get("branch") or (branch if branch.startswith("hersir/") else "hersir/job")
            if want != branch:
                git("checkout", "-q", "-B", want)
                branch = want
            name = step.get("file", f"work-{n}.txt")
            with open(name, "a") as f:
                f.write(step.get("content", f"work {n}\n"))
            git("add", "--", name)
            git("-c", "user.name=Fake", "-c", "user.email=fake@example.com", "commit", "-q", "-m", f"Work {n}")
        if delivering and step.get("push", True) and git("remote", check=False):
            git("push", "-q", "-u", "origin", branch)
            if step.get("merge"):
                git("checkout", "-q", "main")
                git("merge", "-q", "--no-edit", branch)
                git("push", "-q", "origin", "main")
                git("checkout", "-q", branch)
        if step.get("dirty"):
            open("README.md", "a").write("left behind\n")
        if step.get("loose"):
            open(step["loose"], "w").write("new, and in no commit\n")
        text = text or "Worked on it."
        if result != "none":
            commit = step.get("commit") or git("rev-parse", "HEAD", check=False)
            text += (f"\n\n<hersir-result>\nstatus: {result}\nbranch: {branch}\ncommit: {commit}\n"
                     f"pr: {step.get('pr', '')}\nsummary: {step.get('summary', 'Did the work and ran the tests.')}\n"
                     f"question: {step.get('question', '')}\n</hersir-result>")
    elif ROLE in ("tester", "pentester"):
        if step.get("dirty"):
            open("README.md", "a").write("the tester was here\n")
        if step.get("restore"):
            git("checkout", "-q", "--", ".")
        if step.get("checkout"):
            git("checkout", "-q", step["checkout"])
        text = text or "Checked it."
        if step.get("verdict", "pass") != "none":
            text += f"\n\n<hersir-check>\nverdict: {step.get('verdict', 'pass')}\nfindings:\n{step.get('findings', 'none')}\n</hersir-check>"
    else:
        text = text or "Okay."
    say(text)
    entry["said"] = text
    log(entry)
    finish(text, sub_agents=step.get("sub_agents", 0))


while True:
    msg = lines.get()
    if msg is None:
        break
    if msg.get("type") == "control_request" and msg["request"].get("subtype") == "initialize":
        emit({"type": "control_response", "response": {"subtype": "success", "request_id": msg["request_id"], "response": {"models": [
            {"value": "opus", "displayName": "Fake Opus", "description": "The big one", "supportedEffortLevels": ["low", "high"]},
            {"value": "haiku", "displayName": "Fake Haiku", "description": "The quick one"}]}}})
    elif msg.get("type") == "control_request" and msg["request"].get("subtype") == "mcp_status":
        status = open(os.path.join(DIR, "mcp-status")).read().strip() if os.path.exists(os.path.join(DIR, "mcp-status")) else "connected"
        emit({"type": "control_response", "response": {"subtype": "success", "request_id": msg["request_id"], "response": {"mcpServers": [
            {"name": "trello", "status": "pending"}, {"name": "hersir-slim", "status": status, "error": "ENOENT" if status == "failed" else None}]}}})
    elif msg.get("type") == "user":
        try:
            turn("".join(b.get("text", "") for b in msg["message"]["content"]))
        except TurnOver:
            pass
