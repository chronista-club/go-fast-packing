-- R-Peek Chains: GFP 標準チェック（gfp-app Rust + desktop UI + health）。
return {
  id = "check",
  label = "Check",
  description = "mise run check → mise run health",
  slot = "cargo-build",
  phases = {
    { id = "check", label = "Check", cmd = { "mise", "run", "check" } },
    { id = "health", label = "Health", cmd = { "mise", "run", "health" } },
  },
}
