-- R-Peek Chains: GFP 標準チェック（gfp-app Rust + desktop UI + health）。
return {
  id = "check",
  label = "Check",
  description = "bun run check → bun run health",
  slot = "cargo-build",
  phases = {
    { id = "check", label = "Check", cmd = { "bun", "run", "check" } },
    { id = "health", label = "Health", cmd = { "bun", "run", "health" } },
  },
}
