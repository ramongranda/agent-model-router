"""Linux opt-in smoke test with real local CLIs and an isolated Ollama catalog."""
import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import subprocess
import tempfile
import threading
from urllib.request import Request, urlopen


class Catalog(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        body = {"models": [{"name": "qwen2.5-coder:7b"}]} if self.path == "/api/tags" else {"data": []}
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())


root = Path(__file__).resolve().parents[1]
studio = root.parent / "agent-memory-studio/target/debug/amk-dashboard"
with tempfile.TemporaryDirectory(dir=root / "target") as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Catalog) as mock:
    threading.Thread(target=mock.serve_forever, daemon=True).start()
    repo = Path(tmp) / "repo"
    repo.mkdir()
    vault = Path(tmp) / "vault"
    vault.mkdir()
    url = f"http://127.0.0.1:{mock.server_port}"
    env = dict(HOME=tmp, PATH=f"{root}/target/debug:" + os.environ["PATH"],
               LANG="C.UTF-8", OLLAMA_HOST=url, AMR_LMSTUDIO_BASE_URL=url + "/v1",
               DBUS_SESSION_BUS_ADDRESS="unix:path=" + tmp + "/no-bus",
               HF_HUB_OFFLINE="1", BASIC_MEMORY_NO_PROMOS="1", STUDIO_STATE=tmp)

    def run(*args, data=None):
        return subprocess.run(args, cwd=repo, env=env, input=data, text=True,
                              stdout=subprocess.PIPE, timeout=60, check=True).stdout

    run("git", "init", "-q")
    run("basic-memory", "project", "add", "router-lab", str(vault), "--local")
    run("amk", "bind", "--project", "router-lab")
    decision = json.loads(run("amr", "route", "Review code", "--mode", "military", "--json"))
    assert "verification-loop" in decision["ecc_workflows"]
    print("ECC workflow selection passed", flush=True)
    for expected in ("created", "updated"):
        result = json.loads(run("amr", "sync-memory", "--repo", str(repo)))
        assert result["status"] == expected, result["status"]
    review = json.loads(run("amk", "review", data='{"key":"amr.routing.matrix"}'))
    assert len(review["revisions"]) == 2
    print("AMK record and revision passed", flush=True)
    with subprocess.Popen([studio], cwd=repo, env=env, stdout=subprocess.PIPE, text=True) as server:
        try:
            api = server.stdout.readline().strip() + "api/v1/"
            headers = {"x-amk-dashboard": "1", "Content-Type": "application/json"}
            for mode in ("economy", "balanced", "quality", "military"):
                req = Request(api + "router/reevaluate", json.dumps({"mode": mode}).encode(), headers)
                with urlopen(req, timeout=30) as response:
                    report = json.load(response)["report"]
                assert report["mode"] == mode and len(report["tasks"]) == 16
                assert report["amk_memory_connected"] and report["hybrid_ecc"]
                assert any(v and v.startswith("ollama/") for v in report["tasks"].values())
                with urlopen(Request(api + "live", headers=headers), timeout=10) as response:
                    assert json.load(response)["sources"]["router"]["report"] == report
            print("Studio reevaluation and live snapshots passed")
        finally:
            server.terminate()
    mock.shutdown()
