-- R-Peek Chains: 形式検証ゲート（Lean 4 構成的定理証明 35 定理 + Quint 状態機械 34 ケース）。
return {
  id = "formal",
  label = "Formal Verify",
  description = "Lean 4 (0公理) → Quint (34ケース)",
  slot = "formal",
  phases = {
    { id = "lean", label = "Lean 4", cmd = { "mise", "run", "formal:lean" } },
    { id = "quint", label = "Quint", cmd = { "mise", "run", "formal:quint" } },
  },
}
