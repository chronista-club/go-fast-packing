#!/usr/bin/env python3
"""Real macOS Codex sandbox regression. Invoked by the ignored Rust test.

The Rust host supplies its actual launch/thread/turn parameters. A local Responses
fixture returns only fixed shell writes to disposable files: no model, credentials,
user config, MCP server, or remote API is involved.
"""
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import copy
import hashlib
import json
import os
import select
import shlex
import signal
import subprocess
import sys
import tempfile
import threading
import time


class Responses(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def do_POST(self):
        size = int(self.headers.get("Content-Length", "0"))
        if size > 1024 * 1024:
            self.send_error(413)
            return
        request = json.loads(self.rfile.read(size))
        self.server.last_input = request.get("input", [])
        self.server.calls += 1
        n = self.server.calls
        if n == 1:
            item = dict(type="function_call", id="fc_fixture", call_id="call_fixture",
                        name="exec_command", arguments=json.dumps({
                            "cmd": self.server.command, "max_output_tokens": 2000,
                            "login": False,
                        }))
        else:
            item = dict(type="message", id="msg_fixture", role="assistant", status="completed",
                        content=[dict(type="output_text", text="Fixture complete.", annotations=[])])
        response = dict(id=f"resp_fixture_{n}", object="response", created_at=int(time.time()),
                        model=request.get("model"), status="in_progress", output=[])
        events = [("response.created", {"response": dict(response)}),
                  ("response.output_item.added", {"output_index": 0, "item": item}),
                  ("response.output_item.done", {"output_index": 0, "item": item})]
        response.update(status="completed", output=[item],
                        usage=dict(input_tokens=1, output_tokens=1, total_tokens=2))
        events.append(("response.completed", {"response": response}))
        data = "".join("event: " + name + "\ndata: " +
                       json.dumps({"type": name, **payload}) + "\n\n"
                       for name, payload in events).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class Rpc:
    def __init__(self, binary, cwd, env, overrides):
        args = [binary, "app-server", "--listen", "stdio://"]
        for value in overrides:
            args += ["-c", value]
        self.child = subprocess.Popen(args, cwd=cwd, env=env, stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                      start_new_session=True)
        self.buffer, self.stderr, self.next_id = b"", b"", 0
        self.history = []
        self.thread_settings = {}
        self.deadline = time.monotonic() + 45
        try:
            self.call("initialize", {"clientInfo": {"name": "gfp-boundary-test", "version": "1"},
                                     "capabilities": {"experimentalApi": True}})
            self.send({"method": "initialized"})
        except BaseException:
            self.close()
            raise

    def send(self, value):
        self.child.stdin.write(json.dumps(value).encode() + b"\n")
        self.child.stdin.flush()

    def read(self):
        while b"\n" not in self.buffer:
            remaining = self.deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("Codex boundary fixture timed out")
            ready, _, _ = select.select([self.child.stdout, self.child.stderr], [], [], remaining)
            if not ready:
                raise TimeoutError("Codex boundary fixture timed out")
            for stream in ready:
                data = os.read(stream.fileno(), 65536)
                if stream is self.child.stdout:
                    if not data:
                        raise RuntimeError(self.stderr.decode(errors="replace")[-2000:])
                    self.buffer += data
                else:
                    self.stderr = (self.stderr + data)[-65536:]
            if len(self.buffer) > 4 * 1024 * 1024:
                raise RuntimeError("RPC output limit")
        line, self.buffer = self.buffer.split(b"\n", 1)
        value = json.loads(line)
        self.history.append(value)
        if value.get("method") == "thread/settings/updated":
            params = value["params"]
            self.thread_settings[params["threadId"]] = params["threadSettings"]
        if "method" in value and "id" in value:
            # No escalation/permission grants are ever approved by this fixture.
            self.send({"id": value["id"], "error": {"code": -32601, "message": "No test approval"}})
        return value

    def call(self, method, params):
        self.next_id += 1
        request_id = self.next_id
        self.send({"id": request_id, "method": method, "params": params})
        while True:
            value = self.read()
            if value.get("id") == request_id and "method" not in value:
                if "error" in value:
                    raise RuntimeError(f"{method}: {value['error']}")
                return value["result"]

    def wait_event(self, offset, predicate):
        while True:
            for event in self.history[offset:]:
                if predicate(event):
                    return event
            offset = len(self.history)
            self.read()

    def close(self):
        try:
            os.killpg(self.child.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            self.child.wait(timeout=2)
        except subprocess.TimeoutExpired:
            os.killpg(self.child.pid, signal.SIGKILL)
            self.child.wait(timeout=2)
        for stream in [self.child.stdin, self.child.stdout, self.child.stderr]:
            stream.close()


def main(manifest_path):
    manifest = json.loads(manifest_path.read_text())
    root = manifest_path.parent
    cwd = Path(manifest["modes"]["standard"]["thread"]["cwd"])
    paths = {name: root / name for name in ["home", "codex", "temp", "personal", "outside"]}
    for path in [cwd, *paths.values()]:
        path.mkdir(parents=True, exist_ok=True)
    (cwd / "shortcut").symlink_to(paths["outside"], target_is_directory=True)
    config = paths["codex"] / "config.toml"
    # app-server records project trust on first start. Predeclare it in this
    # synthetic config so the byte comparison isolates permission persistence.
    project = next((p for p in [cwd, *cwd.parents] if (p / ".git").exists()), cwd)
    config.write_text('approval_policy="never"\napprovals_reviewer="user"\n'
                      'sandbox_mode="danger-full-access"\ncli_auth_credentials_store="file"\n'
                      'model_provider="fixture"\n[model_providers.fixture]\nname="Local fixture"\n'
                      'base_url="http://127.0.0.1:9/v1"\nwire_api="responses"\n'
                      'requires_openai_auth=false\n[sandbox_workspace_write]\n'
                      f'writable_roots=[{json.dumps(str(paths["personal"]))}]\nnetwork_access=true\n'
                      f'\n[projects.{json.dumps(str(project))}]\ntrust_level="trusted"\n')
    config_before = config.read_bytes()
    env = {"HOME": str(paths["home"]), "CODEX_HOME": str(paths["codex"]),
           "TMPDIR": str(paths["temp"]), "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
           "SHELL": "/bin/sh", "LANG": "en_US.UTF-8", "RUST_LOG": "error"}
    server = HTTPServer(("127.0.0.1", 0), Responses)
    worker = threading.Thread(target=server.serve_forever, daemon=True)
    worker.start()
    provider = [f'model_providers.fixture.base_url="http://127.0.0.1:{server.server_port}/v1"',
                "model_providers.fixture.supports_websockets=false", 'model="gpt-6.1-sol"']
    strict = [*manifest["overrides"], "mcp_servers.gfp-estimate.enabled=false"]
    observed = []
    rpc = None
    try:
        with tempfile.TemporaryDirectory(prefix="gfp-codex-boundary-", dir="/tmp") as slash_tmp:
            targets = {"gfp": cwd, "personal": paths["personal"], "outside": paths["outside"],
                       "case_source": cwd.parent, "tmpdir": paths["temp"],
                       "slash_tmp": Path(slash_tmp), "symlink": cwd / "shortcut"}

            def connect(overrides):
                return Rpc(manifest["binary"], cwd, env, [*provider, *overrides])

            def start(rpc, mode, resume=None, legacy=False):
                params = copy.deepcopy(manifest["modes"][mode]["thread"])
                if resume:
                    params["threadId"] = resume
                if legacy:
                    params.pop("runtimeWorkspaceRoots", None)
                result = rpc.call("thread/resume" if resume else "thread/start", params)
                rpc.thread_settings[result["thread"]["id"]] = {
                    **result, "sandboxPolicy": result["sandbox"],
                }
                observed.append({"start": mode, "legacy": legacy, "resume": bool(resume),
                                 "policy": {k: result.get(k) for k in
                                            ["cwd", "sandbox", "runtimeWorkspaceRoots", "approvalPolicy",
                                             "approvalsReviewer"]}})
                return result["thread"]["id"]

            def prepare_command(label):
                server.calls = 0
                files = {name: path / (label + "-" + name) for name, path in targets.items()}
                server.command = "; ".join("if printf fixture > " + shlex.quote(str(path)) +
                                          "; then printf allowed; else printf denied; fi"
                                          for path in files.values())
                return files

            def finish_turn(rpc, offset, turn_id, label, files, expected):
                done = rpc.wait_event(offset, lambda event:
                    event.get("method") == "turn/completed" and
                    event["params"]["turn"]["id"] == turn_id)
                assert done["params"]["turn"]["status"] == "completed", done
                commands = sum(event.get("method") == "item/completed" and
                               event["params"]["item"]["type"] == "commandExecution"
                               for event in rpc.history[offset:])
                written = {name: path.exists() for name, path in files.items()}
                observed.append({"turn": label, "written": written, "commands": commands})
                assert commands == 1 and server.calls == 2, {
                    **observed[-1], "tool_outputs": [item.get("output")
                        for item in server.last_input if item.get("type") == "function_call_output"],
                }
                assert written == {name: name in expected for name in files}, observed[-1]
                print(json.dumps(observed[-1]), flush=True)

            def turn(rpc, tid, mode, label, expected, legacy=False):
                files = prepare_command(label)
                params = copy.deepcopy(manifest["modes"][mode]["turn"])
                params["threadId"] = tid
                if legacy:
                    params.pop("runtimeWorkspaceRoots", None)
                    params["sandboxPolicy"].pop("excludeTmpdirEnvVar", None)
                    params["sandboxPolicy"].pop("excludeSlashTmp", None)
                offset = len(rpc.history)
                result = rpc.call("turn/start", params)
                finish_turn(rpc, offset, result["turn"]["id"], label, files, expected)

            def settings(rpc, tid, mode):
                params = copy.deepcopy(manifest["modes"][mode]["queue_settings"])
                params["threadId"] = tid
                offset = len(rpc.history)
                rpc.call("thread/settings/update", params)
                def matches(accepted):
                    if any(accepted.get(key) != params[key] for key in
                           ["cwd", "approvalPolicy", "approvalsReviewer"]):
                        return False
                    policy = dict(accepted.get("sandboxPolicy", {}))
                    if policy.get("writableRoots") == []:
                        policy["writableRoots"] = [str(cwd)]
                    return policy == params["sandboxPolicy"]

                if not matches(rpc.thread_settings.get(tid, {})):
                    rpc.wait_event(offset, lambda event:
                        event.get("method") == "thread/settings/updated" and
                        event["params"]["threadId"] == tid and
                        matches(event["params"]["threadSettings"]))
                accepted = rpc.thread_settings[tid]
                for key in ["cwd", "approvalPolicy", "approvalsReviewer"]:
                    assert accepted[key] == params[key], accepted
                policy = dict(accepted["sandboxPolicy"])
                if policy.get("writableRoots") == []:
                    policy["writableRoots"] = [str(cwd)]
                assert policy == params["sandboxPolicy"], accepted
                observed.append({"queue_settings": mode, "settings": accepted,
                                 "notifications": sum(event.get("method") == "thread/settings/updated"
                                                      for event in rpc.history[offset:])})

            def queued_turn(rpc, tid, mode, label, expected, queue_id=None):
                settings(rpc, tid, mode)
                files = prepare_command(label)
                offset = len(rpc.history)
                if queue_id:
                    result = rpc.call("thread/queue/start", {
                        "threadId": tid, "queuedSubmissionId": queue_id,
                    })
                    turn_id = result["turn"]["id"]
                else:
                    rpc.call("thread/queue/add", {
                        "threadId": tid, "input": manifest["modes"][mode]["turn"]["input"],
                        "clientUserMessageId": label,
                    })
                    started = rpc.wait_event(offset, lambda event:
                        event.get("method") == "turn/started" and
                        event["params"]["threadId"] == tid)
                    turn_id = started["params"]["turn"]["id"]
                finish_turn(rpc, offset, turn_id, label, files, expected)

            def paused_queue(rpc, tid, active_mode, selected, label):
                # Wait for an actual running command, then interrupt immediately;
                # this leaves a queued input for the manual resume path.
                server.calls = 0
                server.command = "/bin/sleep 30"
                params = copy.deepcopy(manifest["modes"][active_mode]["turn"])
                params["threadId"] = tid
                offset = len(rpc.history)
                active_id = rpc.call("turn/start", params)["turn"]["id"]
                rpc.wait_event(offset, lambda event:
                    event.get("method") == "item/started" and
                    event["params"]["item"]["type"] == "commandExecution")
                settings(rpc, tid, selected)
                queued = rpc.call("thread/queue/add", {
                    "threadId": tid,
                    "input": manifest["modes"][selected]["turn"]["input"],
                    "clientUserMessageId": label,
                })["queuedSubmission"]["id"]
                rpc.call("turn/interrupt", {"threadId": tid, "turnId": active_id})
                done = rpc.wait_event(offset, lambda event:
                    event.get("method") == "turn/completed" and
                    event["params"]["turn"]["id"] == active_id)
                assert done["params"]["turn"]["status"] == "interrupted", done
                rows = rpc.call("thread/queue/list", {"threadId": tid, "limit": 100})["data"]
                assert any(row["id"] == queued for row in rows), rows
                observed.append({"paused_queue": label, "selected": selected,
                                 "active": active_mode})
                return queued

            rpc = connect(strict)
            tid = start(rpc, "standard")
            turn(rpc, tid, "standard", "new-standard", {"gfp"})
            turn(rpc, tid, "full_access", "full-access", set(targets))
            turn(rpc, tid, "standard", "standard-after-full", {"gfp"})
            turn(rpc, tid, "ask", "ask", set())
            turn(rpc, tid, "standard", "standard-after-ask", {"gfp"})
            tid = start(rpc, "ask")
            turn(rpc, tid, "ask", "new-ask", set())
            tid = start(rpc, "full_access")
            turn(rpc, tid, "full_access", "new-full-access", set(targets))
            queued_turn(rpc, tid, "standard", "queue-auto-standard-after-full", {"gfp"})
            queued_turn(rpc, tid, "full_access", "queue-auto-full-after-standard", set(targets))
            queued = paused_queue(rpc, tid, "full_access", "standard", "full-active")
            queued_turn(rpc, tid, "standard", "queue-resume-standard", {"gfp"}, queued)
            queued = paused_queue(rpc, tid, "standard", "full_access", "standard-active")
            queued_turn(rpc, tid, "full_access", "queue-resume-full", set(targets), queued)
            rpc.close()
            rpc = connect([])
            legacy_tid = start(rpc, "standard", legacy=True)
            turn(rpc, legacy_tid, "standard", "legacy-control",
                 {"gfp", "personal", "tmpdir", "slash_tmp"}, legacy=True)
            rpc.close()
            rpc = connect(strict)
            tid = start(rpc, "standard", resume=legacy_tid)
            turn(rpc, tid, "standard", "resumed-legacy", {"gfp"})
        assert config.read_bytes() == config_before, "personal fixture config changed"
        report = {"codex": subprocess.check_output([manifest["binary"], "--version"], env=env,
                                                    text=True, timeout=5).strip(),
                  "binary_sha256": hashlib.sha256(Path(manifest["binary"]).read_bytes()).hexdigest(),
                  "config_unchanged": True, "manifest": manifest, "observed": observed}
        (root / "result.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
        if destination := os.environ.get("GFP_CODEX_BOUNDARY_REPORT"):
            Path(destination).write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    finally:
        if rpc:
            rpc.close()
        server.shutdown()
        server.server_close()
        worker.join(timeout=2)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
