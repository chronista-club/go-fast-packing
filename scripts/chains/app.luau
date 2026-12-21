-- R-Peek Chains: GFP デスクトップアプリ（UI + Rust + 同梱 MCP）をビルド・署名して起動する。
-- launch フェーズは既存 dev プロセスを終了して新セッションで起動するため、アプリ起動後すぐに chain が Succeeded で完了する。
return function(_ctx)
  local build_sh = [[
set -euo pipefail
taskpolicy -c utility cargo build -p gfp-app
taskpolicy -c utility cargo build -p gfp-estimate
taskpolicy -c utility cargo build -p cad-plan --bin gfp-plan
taskpolicy -c utility cargo build -p gfp-law --bin gfp-law
codesign -s "${GFP_CODESIGN_IDENTITY:--}" --identifier works.gfp.app --force target/debug/gfp-app
codesign -dv target/debug/gfp-app 2>&1 | grep -E '^(Identifier|Authority=Apple Dev|Signature=adhoc)' | sed 's/^/  署名: /'
]]

  local launch_py = [[
import os, signal, subprocess, time

bin_path = os.path.abspath("target/debug/gfp-app")
if not os.path.exists(bin_path):
    raise SystemExit(f"✗ binary not found: {bin_path}")

# 既存の dev プロセスがあれば終了してから起動し直す
r = subprocess.run(["pgrep", "-f", bin_path], capture_output=True, text=True)
for line in r.stdout.splitlines():
    if line.strip().isdigit():
        pid = int(line.strip())
        if pid != os.getpid():
            try:
                os.kill(pid, signal.SIGTERM)
            except OSError:
                pass
time.sleep(0.3)

log = open("/tmp/gfp-app-dev.log", "ab")
proc = subprocess.Popen(
    [bin_path],
    stdin=subprocess.DEVNULL,
    stdout=log,
    stderr=subprocess.STDOUT,
    start_new_session=True,
    close_fds=True,
)
log.close()
print(f"✓ launched {bin_path} (pid={proc.pid}, log=/tmp/gfp-app-dev.log)")
]]

  return {
    id = "app",
    label = "Run GFP App",
    description = "UI bundle → gfp-app + MCP ビルド・署名 → 起動",
    slot = "cargo-build",
    phases = {
      { id = "bundle", label = "Bundle UI", cmd = { "mise", "run", "build-ui" } },
      { id = "build", label = "Build & Sign", cmd = { "bash", "-lc", build_sh } },
      { id = "launch", label = "Launch", cmd = { "python3", "-c", launch_py } },
    },
  }
end
