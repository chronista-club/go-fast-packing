-- R-Peek Chains: GFP ネイティブ GPUI シェル（Design 50 Phase 1）をビルド・署名して起動する。
-- 現行 WebView 版（app）と並走して実機確認できる。
return function(_ctx)
  local build_sh = [[
set -euo pipefail
taskpolicy -c utility cargo build -p gfp-gpui
taskpolicy -c utility cargo build -p gfp-estimate
taskpolicy -c utility cargo build -p cad-plan --bin gfp-plan
taskpolicy -c utility cargo build -p gfp-law --bin gfp-law
codesign -s "${GFP_CODESIGN_IDENTITY:--}" --identifier works.gfp.gpui --force target/debug/gfp-gpui
codesign -dv target/debug/gfp-gpui 2>&1 | grep -E '^(Identifier|Authority=Apple Dev|Signature=adhoc)' | sed 's/^/  署名: /'
]]

  local launch_py = [[
import os, signal, subprocess, time

bin_path = os.path.abspath("target/debug/gfp-gpui")
if not os.path.exists(bin_path):
    raise SystemExit(f"✗ binary not found: {bin_path}")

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

log = open("/tmp/gfp-gpui-dev.log", "ab")
proc = subprocess.Popen(
    [bin_path],
    stdin=subprocess.DEVNULL,
    stdout=log,
    stderr=subprocess.STDOUT,
    start_new_session=True,
    close_fds=True,
)
log.close()
print(f"✓ launched {bin_path} (pid={proc.pid}, log=/tmp/gfp-gpui-dev.log)")
]]

  return {
    id = "app-gpui",
    label = "Run GFP GPUI",
    description = "gfp-gpui + MCP ビルド・署名 → 起動（Design 50 Phase 1）",
    slot = "cargo-build",
    phases = {
      { id = "build", label = "Build & Sign", cmd = { "bash", "-lc", build_sh } },
      { id = "launch", label = "Launch", cmd = { "python3", "-c", launch_py } },
    },
  }
end
