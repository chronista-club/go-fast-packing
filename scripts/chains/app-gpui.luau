-- R-Peek Chains: GFP ネイティブ GPUI シェル（Design 50）を .app バンドル化・署名して起動する。
-- 現行 WebView 版（app）と並走して実機確認でき、Dock / Cmd+Tab にも GFP アイコンが付く。
return function(_ctx)
  local launch_py = [[
import os, signal, subprocess, time

app_path = os.path.abspath("target/debug/GFP GPUI.app")
bin_path = os.path.join(app_path, "Contents", "MacOS", "gfp-gpui")
legacy_bin = os.path.abspath("target/debug/gfp-gpui")
if not os.path.exists(bin_path):
    raise SystemExit(f"✗ bundle binary not found: {bin_path}")

for target in (bin_path, legacy_bin):
    r = subprocess.run(["pgrep", "-f", target], capture_output=True, text=True)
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
print(f"✓ launched {app_path} (pid={proc.pid}, log=/tmp/gfp-gpui-dev.log)")
]]

  return {
    id = "app-gpui",
    label = "Run GFP GPUI",
    description = "gfp-gpui + MCP を .app バンドル化・署名 → 起動",
    slot = "cargo-build",
    phases = {
      { id = "build", label = "Build & Bundle", cmd = { "bash", "scripts/bundle-gpui-mac.sh" } },
      { id = "launch", label = "Launch", cmd = { "python3", "-c", launch_py } },
    },
  }
end
