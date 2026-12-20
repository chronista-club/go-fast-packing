/-
  Go Fast Packing — 無損失 KDL バイト編集核 (crates/cad/cad-plan/src/edit/*) 構造モデル・構成的定理証明

  対象実コード:
    1. crates/cad/cad-plan/src/edit/text.rs : newline_matching / newline_prefix, replace_range 局所性, insert/remove 往復
    2. crates/cad/cad-plan/src/edit/wall.rs : remove_wall の降順・再解析削除と共有区切り ("; ")・コメント保持
    3. crates/cad/cad-plan/src/edit/node.rs : quoted_entry の KDL v2 文字列エスケープ往復無損失性

  規律:
    - 外部パッケージ非依存・空公理（全定理で `does not depend on any axioms`）
    - 正定理（現行規則の成立）＋ 反例定理（規則を外した誤実装が壊れること）の両方を構成的に証明
-/

namespace Gfp.KdlEdit

/-- 改行判定用の構成的文字表現（`\r`, `\n`, それ以外の任意コードポイント）。 -/
inductive LineChar where
  | cr
  | lf
  | other (code : Nat)

-- ════════════════════════════════════════════════════════════════
-- 1. 改行コード最長一致規則 (edit/text.rs::newline_matching)
-- ════════════════════════════════════════════════════════════════

/-- 実装 `["\r\n", "\r", "\n"]` に対応する最長一致の改行接頭辞判定。 -/
def newlinePrefix : List LineChar → Option (List LineChar)
  | [] => none
  | c1 :: t1 =>
    match c1 with
    | LineChar.cr =>
      match t1 with
      | [] => some [LineChar.cr]
      | c2 :: _ =>
        match c2 with
        | LineChar.lf      => some [LineChar.cr, LineChar.lf]
        | LineChar.cr      => some [LineChar.cr]
        | LineChar.other _ => some [LineChar.cr]
    | LineChar.lf      => some [LineChar.lf]
    | LineChar.other _ => none

/-- 比較用（誤順）: `\r` を `\r\n` より先に判定してしまう誤実装。 -/
def naiveNewlinePrefix : List LineChar → Option (List LineChar)
  | [] => none
  | c1 :: _ =>
    match c1 with
    | LineChar.cr      => some [LineChar.cr]
    | LineChar.lf      => some [LineChar.lf]
    | LineChar.other _ => none

/-- 正定理 1a: CRLF 始まりの入力に対し `newlinePrefix` は常に `\r\n` 全体を選択し、`\r` 単体で切り詰めない。 -/
theorem newlinePrefix_crlf_exact (rest : List LineChar) :
    newlinePrefix (LineChar.cr :: LineChar.lf :: rest) = some [LineChar.cr, LineChar.lf] :=
  rfl

#print axioms newlinePrefix_crlf_exact

/-- 正定理 1b: `newlinePrefix` が `some nl` を返すとき、`nl` は入力の非空接頭辞かつ `\r\n` の途中で切れない。 -/
theorem newlinePrefix_sound (cs nl : List LineChar) (h : newlinePrefix cs = some nl) :
    ∃ rest, cs = nl ++ rest ∧ nl.length > 0 ∧ ¬(nl = [LineChar.cr] ∧ ∃ tail, rest = LineChar.lf :: tail) := by
  cases cs with
  | nil => cases h
  | cons c1 t1 =>
    cases c1 with
    | cr =>
      cases t1 with
      | nil =>
        cases h
        exact ⟨[], rfl, Nat.zero_lt_succ 0, fun ⟨_, _, hnil⟩ => by cases hnil⟩
      | cons c2 t2 =>
        cases c2 with
        | lf =>
          cases h
          exact ⟨t2, rfl, Nat.zero_lt_succ 1, fun ⟨heq, _⟩ => by cases heq⟩
        | cr =>
          cases h
          exact ⟨LineChar.cr :: t2, rfl, Nat.zero_lt_succ 0, fun ⟨_, _, hcons⟩ => by cases hcons⟩
        | other n =>
          cases h
          exact ⟨LineChar.other n :: t2, rfl, Nat.zero_lt_succ 0, fun ⟨_, _, hcons⟩ => by cases hcons⟩
    | lf =>
      cases h
      exact ⟨t1, rfl, Nat.zero_lt_succ 0, fun ⟨heq, _⟩ => by cases heq⟩
    | other _ =>
      cases h

#print axioms newlinePrefix_sound

/-- 反例定理 1c: `\r` を先に照合する誤実装は CRLF を `\r` 単体で切り詰め、後続に孤立 `\n` を残す。 -/
theorem naiveNewlinePrefix_truncates_crlf (rest : List LineChar) :
    naiveNewlinePrefix (LineChar.cr :: LineChar.lf :: rest) = some [LineChar.cr] :=
  rfl

#print axioms naiveNewlinePrefix_truncates_crlf

-- ════════════════════════════════════════════════════════════════
-- 2. バイト/文字区間置換の局所性と降順適用 (edit/text.rs)
-- ════════════════════════════════════════════════════════════════

/-- 構成的 `take`（空公理証明用）。 -/
def takeN {α : Type} : Nat → List α → List α
  | 0, _           => []
  | _, []          => []
  | n + 1, x :: xs => x :: takeN n xs

/-- 構成的 `drop`（空公理証明用）。 -/
def dropN {α : Type} : Nat → List α → List α
  | 0, xs          => xs
  | _, []          => []
  | n + 1, _ :: xs => dropN n xs

/-- `String::replace_range(start..stop, rep)` のリストモデル。 -/
def replaceRange {α : Type} (xs : List α) (start stop : Nat) (rep : List α) : List α :=
  takeN start xs ++ rep ++ dropN stop xs

/-- `String::insert_str(offset, ins)` のリストモデル。 -/
def insertAt {α : Type} (xs : List α) (offset : Nat) (ins : List α) : List α :=
  replaceRange xs offset offset ins

theorem append_nil_eq {α : Type} (xs : List α) : xs ++ [] = xs := by
  induction xs with
  | nil => rfl
  | cons x xs ih => exact congrArg (List.cons x) ih

#print axioms append_nil_eq

theorem append_assoc_eq {α : Type} (a b c : List α) : (a ++ b) ++ c = a ++ (b ++ c) := by
  induction a with
  | nil => rfl
  | cons x xs ih => exact congrArg (List.cons x) ih

#print axioms append_assoc_eq

theorem length_append_eq {α : Type} (a b : List α) : (a ++ b).length = a.length + b.length := by
  induction a with
  | nil =>
    change b.length = 0 + b.length
    exact (Nat.zero_add b.length).symm
  | cons x xs ih =>
    change (xs ++ b).length + 1 = (xs.length + 1) + b.length
    rw [ih]
    exact (Nat.succ_add xs.length b.length).symm

#print axioms length_append_eq

theorem takeN_dropN_eq {α : Type} (n : Nat) (xs : List α) : takeN n xs ++ dropN n xs = xs := by
  induction n generalizing xs with
  | zero => rfl
  | succ k ih =>
    cases xs with
    | nil => rfl
    | cons x xs => exact congrArg (List.cons x) (ih xs)

#print axioms takeN_dropN_eq

theorem takeN_append_exact {α : Type} (a b : List α) : takeN a.length (a ++ b) = a := by
  induction a with
  | nil => rfl
  | cons x xs ih => exact congrArg (List.cons x) ih

#print axioms takeN_append_exact

theorem dropN_append_exact {α : Type} (a b : List α) : dropN a.length (a ++ b) = b := by
  induction a with
  | nil => rfl
  | cons x xs ih => exact ih

#print axioms dropN_append_exact

theorem length_takeN_of_le {α : Type} (n : Nat) (xs : List α) (h : n ≤ xs.length) :
    (takeN n xs).length = n := by
  induction n generalizing xs with
  | zero => rfl
  | succ k ih =>
    cases xs with
    | nil => cases h
    | cons x xs =>
      change (takeN k xs).length + 1 = k + 1
      exact congrArg Nat.succ (ih xs (Nat.le_of_succ_le_succ h))

#print axioms length_takeN_of_le

/-- 正定理 2a (前方局所性): `start ≤ xs.length` なら、`replaceRange` は `start` より前の文字を 1 文字も変えない。 -/
theorem replaceRange_preserves_prefix {α : Type} (xs rep : List α) (start stop : Nat)
    (h : start ≤ xs.length) :
    takeN start (replaceRange xs start stop rep) = takeN start xs := by
  unfold replaceRange
  rw [append_assoc_eq]
  have hlen : (takeN start xs).length = start := length_takeN_of_le start xs h
  have hstep := takeN_append_exact (takeN start xs) (rep ++ dropN stop xs)
  rw [hlen] at hstep
  exact hstep

#print axioms replaceRange_preserves_prefix

/-- 正定理 2b (後方局所性): `start ≤ xs.length` なら、`replaceRange` は `stop` 以降の文字を 1 文字も変えない。 -/
theorem replaceRange_preserves_suffix {α : Type} (xs rep : List α) (start stop : Nat)
    (h : start ≤ xs.length) :
    dropN (start + rep.length) (replaceRange xs start stop rep) = dropN stop xs := by
  unfold replaceRange
  have hlen : (takeN start xs ++ rep).length = start + rep.length := by
    rw [length_append_eq, length_takeN_of_le start xs h]
  have hstep := dropN_append_exact (takeN start xs ++ rep) (dropN stop xs)
  rw [hlen] at hstep
  exact hstep

#print axioms replaceRange_preserves_suffix

/-- 正定理 2c (挿入→削除の完全往復): `insertAt` で挿入した区間を直後に削除すると原文と完全一致する。 -/
theorem insertAt_remove_roundtrip {α : Type} (xs ins : List α) (offset : Nat)
    (h : offset ≤ xs.length) :
    replaceRange (insertAt xs offset ins) offset (offset + ins.length) [] = xs := by
  unfold replaceRange insertAt
  rw [replaceRange_preserves_prefix xs ins offset offset h]
  rw [replaceRange_preserves_suffix xs ins offset offset h]
  rw [append_nil_eq]
  exact takeN_dropN_eq offset xs

#print axioms insertAt_remove_roundtrip

theorem takeN_of_le_append {α : Type} (k : Nat) (a b : List α) (h : k ≤ a.length) :
    takeN k (a ++ b) = takeN k a := by
  induction k generalizing a with
  | zero => rfl
  | succ m ih =>
    cases a with
    | nil => cases h
    | cons x xs => exact congrArg (List.cons x) (ih xs (Nat.le_of_succ_le_succ h))

#print axioms takeN_of_le_append

theorem dropN_of_le_append {α : Type} (k : Nat) (a b : List α) (h : k ≤ a.length) :
    dropN k (a ++ b) = dropN k a ++ b := by
  induction k generalizing a with
  | zero => rfl
  | succ m ih =>
    cases a with
    | nil => cases h
    | cons x xs => exact ih xs (Nat.le_of_succ_le_succ h)

#print axioms dropN_of_le_append

theorem takeN_takeN_of_le {α : Type} (s1 s2 : Nat) (xs : List α) (h : s1 ≤ s2) :
    takeN s1 (takeN s2 xs) = takeN s1 xs := by
  induction s1 generalizing s2 xs with
  | zero => rfl
  | succ k1 ih =>
    cases s2 with
    | zero => cases h
    | succ k2 =>
      cases xs with
      | nil => rfl
      | cons x xs => exact congrArg (List.cons x) (ih k2 xs (Nat.le_of_succ_le_succ h))

#print axioms takeN_takeN_of_le

theorem takeN_nil {α : Type} (n : Nat) : takeN n ([] : List α) = [] := by
  cases n <;> rfl

#print axioms takeN_nil

theorem dropN_takeN_comm {α : Type} (e1 s2 : Nat) (xs : List α) :
    dropN e1 (takeN s2 xs) = takeN (s2 - e1) (dropN e1 xs) := by
  induction e1 generalizing s2 xs with
  | zero =>
    rw [Nat.sub_zero]
    rfl
  | succ k1 ih =>
    cases s2 with
    | zero =>
      rw [Nat.zero_sub]
      rfl
    | succ k2 =>
      cases xs with
      | nil =>
        change dropN (k1 + 1) [] = takeN (k2 + 1 - (k1 + 1)) []
        rw [takeN_nil]
        rfl
      | cons x xs =>
        rw [Nat.succ_sub_succ]
        exact ih k2 xs

#print axioms dropN_takeN_comm

/-- 正定理 2d (非重複 2 区間の降順適用): `s1 ≤ e1 ≤ s2 ≤ e2 ≤ xs.length` のとき、
    後ろの区間 `(s2, e2)` を先に置換してから前の区間 `(s1, e1)` を置換すると、
    前方のオフセットが一切ずれず、中間の無関係区間 `takeN (s2 - e1) (dropN e1 xs)` と
    前後テキストがそのまま保存された正規結果になる。 -/
theorem descending_two_edits_exact {α : Type} (xs rep1 rep2 : List α)
    (s1 e1 s2 e2 : Nat)
    (h1 : s1 ≤ e1) (h2 : e1 ≤ s2) (h3 : s2 ≤ xs.length) :
    replaceRange (replaceRange xs s2 e2 rep2) s1 e1 rep1 =
      takeN s1 xs ++ rep1 ++ takeN (s2 - e1) (dropN e1 xs) ++ rep2 ++ dropN e2 xs := by
  unfold replaceRange
  have hlen_s2 : (takeN s2 xs).length = s2 := length_takeN_of_le s2 xs h3
  have hs1_le_s2 : s1 ≤ s2 := Nat.le_trans h1 h2
  have hs1_le_len : s1 ≤ (takeN s2 xs).length := by rw [hlen_s2]; exact hs1_le_s2
  have he1_le_len : e1 ≤ (takeN s2 xs).length := by rw [hlen_s2]; exact h2
  have htake : takeN s1 (takeN s2 xs ++ rep2 ++ dropN e2 xs) = takeN s1 xs := by
    rw [append_assoc_eq]
    rw [takeN_of_le_append s1 (takeN s2 xs) (rep2 ++ dropN e2 xs) hs1_le_len]
    exact takeN_takeN_of_le s1 s2 xs hs1_le_s2
  have hdrop : dropN e1 (takeN s2 xs ++ rep2 ++ dropN e2 xs) =
      takeN (s2 - e1) (dropN e1 xs) ++ rep2 ++ dropN e2 xs := by
    rw [append_assoc_eq]
    rw [dropN_of_le_append e1 (takeN s2 xs) (rep2 ++ dropN e2 xs) he1_le_len]
    rw [dropN_takeN_comm]
    rw [← append_assoc_eq]
  rw [htake, hdrop]
  rw [← append_assoc_eq, ← append_assoc_eq]

#print axioms descending_two_edits_exact

/-- 反例定理 2e (昇順適用によるオフセット破壊): 前の区間 `(0..1)` を先に長さ 0 へ削除してから
    元のオフセット `(2..3)` で後ろの区間を削除すると、期待する `[2, 4]` ではなく
    3 番目要素 `4` を誤削除した `[2, 3]` になる。 -/
theorem ascending_two_edits_corrupts_offset :
    replaceRange (replaceRange ([1, 2, 3, 4] : List Nat) 0 1 []) 2 3 [] = [2, 3] :=
  rfl

#print axioms ascending_two_edits_corrupts_offset

-- ════════════════════════════════════════════════════════════════
-- 3. 共有区切り ("; ") を持つ行内隣接ノードの逆順削除 (edit/wall.rs::remove_wall)
-- ════════════════════════════════════════════════════════════════

/-- 位置 `idx` の要素を 1 つ取り除く。 -/
def removeAt {α : Type} : List α → Nat → List α
  | [], _          => []
  | _ :: xs, 0     => xs
  | x :: xs, n + 1 => x :: removeAt xs n

/-- 複数インデックスを順に削除する（`wall.rs::remove_wall` の `for index in indices.into_iter().rev()` モデル）。 -/
def removeAll {α : Type} (xs : List α) (idxs : List Nat) : List α :=
  idxs.foldl removeAt xs

/-- 添字付きフィルタ（単一インデックス `target` を除外する仕様）。 -/
def filterNotSingleAux {α : Type} (target : Nat) : Nat → List α → List α
  | _, []      => []
  | i, x :: xs =>
    if Nat.beq i target then filterNotSingleAux target (i + 1) xs
    else x :: filterNotSingleAux target (i + 1) xs

def filterNotSingle {α : Type} (xs : List α) (target : Nat) : List α :=
  filterNotSingleAux target 0 xs

theorem natBeq_self (n : Nat) : Nat.beq n n = true := by
  induction n with
  | zero => rfl
  | succ k ih => exact ih

#print axioms natBeq_self

theorem natBeq_false_of_lt {a b : Nat} (h : a < b) : Nat.beq a b = false := by
  induction a generalizing b with
  | zero =>
    cases b with
    | zero => cases h
    | succ _ => rfl
  | succ k ih =>
    cases b with
    | zero => cases h
    | succ m => exact ih (Nat.lt_of_succ_lt_succ h)

#print axioms natBeq_false_of_lt

theorem natBeq_false_of_gt {a b : Nat} (h : b < a) : Nat.beq a b = false := by
  induction b generalizing a with
  | zero =>
    cases a with
    | zero => cases h
    | succ _ => rfl
  | succ k ih =>
    cases a with
    | zero => cases h
    | succ m => exact ih (Nat.lt_of_succ_lt_succ h)

#print axioms natBeq_false_of_gt

theorem filterNotSingleAux_of_gt {α : Type} (target m : Nat) (ys : List α) (h : target < m) :
    filterNotSingleAux target m ys = ys := by
  induction ys generalizing m with
  | nil => rfl
  | cons y ys ih =>
    change (if Nat.beq m target then filterNotSingleAux target (m + 1) ys
            else y :: filterNotSingleAux target (m + 1) ys) = y :: ys
    rw [natBeq_false_of_gt h]
    exact congrArg (List.cons y) (ih (m + 1) (Nat.lt_trans h (Nat.lt_succ_self m)))

#print axioms filterNotSingleAux_of_gt

/-- 正定理 3a: `removeAt xs k` は添字 `k` の要素のみを取り除き、他要素の順序を完全に保つ。 -/
theorem removeAt_eq_filterNotSingle {α : Type} (xs : List α) (k : Nat) :
    removeAt xs k = filterNotSingle xs k := by
  have hgen : ∀ (base : Nat) (xs : List α) (k : Nat),
      removeAt xs k = filterNotSingleAux (base + k) base xs := by
    intro base xs
    induction xs generalizing base with
    | nil =>
      intro k
      cases k <;> rfl
    | cons x xs ih =>
      intro k
      cases k with
      | zero =>
        change xs = (if Nat.beq base (base + 0) then filterNotSingleAux (base + 0) (base + 1) xs
                     else x :: filterNotSingleAux (base + 0) (base + 1) xs)
        rw [Nat.add_zero, natBeq_self]
        exact (filterNotSingleAux_of_gt base (base + 1) xs (Nat.lt_succ_self base)).symm
      | succ k' =>
        have hlt : base < base + (k' + 1) := Nat.lt_add_of_pos_right (Nat.succ_pos k')
        change x :: removeAt xs k' =
          (if Nat.beq base (base + (k' + 1)) then filterNotSingleAux (base + (k' + 1)) (base + 1) xs
           else x :: filterNotSingleAux (base + (k' + 1)) (base + 1) xs)
        rw [natBeq_false_of_lt hlt]
        have hshift : base + (k' + 1) = (base + 1) + k' := by
          rw [Nat.add_comm k' 1, ← Nat.add_assoc]
        rw [hshift]
        exact congrArg (List.cons x) (ih (base + 1) k')
  have h0 := hgen 0 xs k
  rw [Nat.zero_add] at h0
  exact h0

#print axioms removeAt_eq_filterNotSingle

/-- 実装 `text.rs::remove_node` の `paired_start` 分岐（直前ノードの `; ` 区切りから対象ノード本体までを削除）。 -/
def removeInlinePairedSecond {α : Type} (xs : List α) (pairStart stop : Nat) : List α :=
  replaceRange xs pairStart stop []

/-- 実装 `text.rs::remove_node` の `tail_has_comment` 分岐（対象ノード＋終端を置換しつつ `tail` を復元し、
    `format.terminator != ";"` のときのみ `term` を復元する — `text.rs:90-95` に対応）。 -/
def removeNodeWithTailComment {α : Type} (xs : List α) (start stop : Nat)
    (tail term : List α) (isSemicolonTerm : Bool) : List α :=
  let rep := match isSemicolonTerm with
    | true  => tail
    | false => tail ++ term
  replaceRange xs start stop rep

/-- 比較用（誤実装）: `tail_has_comment` 分岐を省略して終端ごと空置換してしまう削除。 -/
def naiveRemoveNodeDroppingComment {α : Type} (xs : List α) (start stop : Nat) : List α :=
  replaceRange xs start stop []

/-- 正定理 3b (`paired_start` 分岐): フラット列 `prefix ++ n0 ++ sep ++ n1 ++ tail ++ term ++ after` から
    共有区切り `sep` と第 2 ノード `n1` の区間を削除すると、第 1 ノード `n0` と末尾コメント `tail ++ term` が 1 バイトも失われない。 -/
theorem removeInlinePairedSecond_preserves_first_and_comment {α : Type}
    (pre n0 sep n1 tail term after : List α) :
    let flat := pre ++ n0 ++ sep ++ n1 ++ tail ++ term ++ after
    let pairStart := (pre ++ n0).length
    let stop := pairStart + (sep ++ n1).length
    removeInlinePairedSecond flat pairStart stop = pre ++ n0 ++ tail ++ term ++ after := by
  dsimp only [removeInlinePairedSecond, replaceRange]
  have h1 : pre ++ n0 ++ sep ++ n1 ++ tail ++ term ++ after =
      (pre ++ n0) ++ (sep ++ n1 ++ tail ++ term ++ after) := by
    rw [append_assoc_eq (pre ++ n0) sep n1]
    rw [append_assoc_eq (pre ++ n0) (sep ++ n1) tail]
    rw [append_assoc_eq (pre ++ n0) (sep ++ n1 ++ tail) term]
    rw [append_assoc_eq (pre ++ n0) (sep ++ n1 ++ tail ++ term) after]
  have h2 : pre ++ n0 ++ sep ++ n1 ++ tail ++ term ++ after =
      ((pre ++ n0) ++ (sep ++ n1)) ++ (tail ++ term ++ after) := by
    rw [append_assoc_eq (pre ++ n0) sep n1]
    rw [append_assoc_eq ((pre ++ n0) ++ (sep ++ n1)) tail term]
    rw [append_assoc_eq ((pre ++ n0) ++ (sep ++ n1)) (tail ++ term) after]
  have htake : takeN (pre ++ n0).length (pre ++ n0 ++ sep ++ n1 ++ tail ++ term ++ after) = pre ++ n0 := by
    rw [h1]
    exact takeN_append_exact (pre ++ n0) (sep ++ n1 ++ tail ++ term ++ after)
  have hdrop : dropN ((pre ++ n0).length + (sep ++ n1).length)
      (pre ++ n0 ++ sep ++ n1 ++ tail ++ term ++ after) = tail ++ term ++ after := by
    rw [h2]
    have hlen : ((pre ++ n0) ++ (sep ++ n1)).length = (pre ++ n0).length + (sep ++ n1).length :=
      length_append_eq (pre ++ n0) (sep ++ n1)
    rw [← hlen]
    exact dropN_append_exact ((pre ++ n0) ++ (sep ++ n1)) (tail ++ term ++ after)
  rw [htake, hdrop, append_nil_eq]
  rw [← append_assoc_eq (pre ++ n0) (tail ++ term) after]
  rw [← append_assoc_eq (pre ++ n0) tail term]

#print axioms removeInlinePairedSecond_preserves_first_and_comment

/-- 正定理 3c (`tail_has_comment`・非セミコロン終端): `isSemicolonTerm = false` のとき、
    `pre ++ n0 ++ tail ++ term ++ after` から `n0` を削除すると前後と `tail ++ term` が保存される。 -/
theorem removeNodeWithTailComment_preserves_comment {α : Type}
    (pre n0 tail term after : List α) :
    let flat := pre ++ n0 ++ tail ++ term ++ after
    let start := pre.length
    let stop := start + (n0 ++ tail ++ term).length
    removeNodeWithTailComment flat start stop tail term false = pre ++ tail ++ term ++ after := by
  dsimp only [removeNodeWithTailComment, replaceRange]
  have h1 : pre ++ n0 ++ tail ++ term ++ after = pre ++ (n0 ++ tail ++ term ++ after) := by
    rw [append_assoc_eq pre n0 tail]
    rw [append_assoc_eq pre (n0 ++ tail) term]
    rw [append_assoc_eq pre (n0 ++ tail ++ term) after]
  have h2 : pre ++ n0 ++ tail ++ term ++ after = (pre ++ (n0 ++ tail ++ term)) ++ after := by
    rw [h1, ← append_assoc_eq pre (n0 ++ tail ++ term) after]
  have htake : takeN pre.length (pre ++ n0 ++ tail ++ term ++ after) = pre := by
    rw [h1]
    exact takeN_append_exact pre (n0 ++ tail ++ term ++ after)
  have hdrop : dropN (pre.length + (n0 ++ tail ++ term).length)
      (pre ++ n0 ++ tail ++ term ++ after) = after := by
    rw [h2]
    have hlen : (pre ++ (n0 ++ tail ++ term)).length = pre.length + (n0 ++ tail ++ term).length :=
      length_append_eq pre (n0 ++ tail ++ term)
    rw [← hlen]
    exact dropN_append_exact (pre ++ (n0 ++ tail ++ term)) after
  rw [htake, hdrop]
  rw [← append_assoc_eq pre tail term]

#print axioms removeNodeWithTailComment_preserves_comment

/-- 正定理 3d (`tail_has_comment`・セミコロン終端): `isSemicolonTerm = true`（`format.terminator == ";"`）のとき、
    `tail`（コメント）を保存しつつセミコロン終端 `term` を復元しない（`text.rs:93-94` と一致）。 -/
theorem removeNodeWithTailComment_semicolon_omits_term {α : Type}
    (pre n0 tail term after : List α) :
    let flat := pre ++ n0 ++ tail ++ term ++ after
    let start := pre.length
    let stop := start + (n0 ++ tail ++ term).length
    removeNodeWithTailComment flat start stop tail term true = pre ++ tail ++ after := by
  dsimp only [removeNodeWithTailComment, replaceRange]
  have h1 : pre ++ n0 ++ tail ++ term ++ after = pre ++ (n0 ++ tail ++ term ++ after) := by
    rw [append_assoc_eq pre n0 tail]
    rw [append_assoc_eq pre (n0 ++ tail) term]
    rw [append_assoc_eq pre (n0 ++ tail ++ term) after]
  have h2 : pre ++ n0 ++ tail ++ term ++ after = (pre ++ (n0 ++ tail ++ term)) ++ after := by
    rw [h1, ← append_assoc_eq pre (n0 ++ tail ++ term) after]
  have htake : takeN pre.length (pre ++ n0 ++ tail ++ term ++ after) = pre := by
    rw [h1]
    exact takeN_append_exact pre (n0 ++ tail ++ term ++ after)
  have hdrop : dropN (pre.length + (n0 ++ tail ++ term).length)
      (pre ++ n0 ++ tail ++ term ++ after) = after := by
    rw [h2]
    have hlen : (pre ++ (n0 ++ tail ++ term)).length = pre.length + (n0 ++ tail ++ term).length :=
      length_append_eq pre (n0 ++ tail ++ term)
    rw [← hlen]
    exact dropN_append_exact (pre ++ (n0 ++ tail ++ term)) after
  rw [htake, hdrop]

#print axioms removeNodeWithTailComment_semicolon_omits_term

/-- 正定理 3e (2 段階の逆順フラット削除): `pre ++ n0 ++ sep ++ n1 ++ tail ++ term ++ after` に対し
    後ろから `removeInlinePairedSecond`（`n1` と共有 `; ` を削除）→ `removeNodeWithTailComment`（非セミコロン終端）の
    2 段を適用すると、末尾コメント `tail ++ term` と前後テキストが完全に保存される。 -/
theorem remove_inline_pair_desc_preserves_comment {α : Type}
    (pre n0 sep n1 tail term after : List α) :
    let flat0 := pre ++ n0 ++ sep ++ n1 ++ tail ++ term ++ after
    let flat1 := removeInlinePairedSecond flat0 (pre ++ n0).length ((pre ++ n0).length + (sep ++ n1).length)
    removeNodeWithTailComment flat1 pre.length (pre.length + (n0 ++ tail ++ term).length) tail term false =
      pre ++ tail ++ term ++ after := by
  dsimp only
  rw [removeInlinePairedSecond_preserves_first_and_comment]
  exact removeNodeWithTailComment_preserves_comment pre n0 tail term after

#print axioms remove_inline_pair_desc_preserves_comment

/-- 反例定理 3e (`tail_has_comment` 分岐省略によるコメント消失): 終端ごと空置換する誤実装では
    `tail ++ term` が完全に失われ `pre ++ after` だけが残る。 -/
theorem naiveRemoveNodeDroppingComment_loses_comment {α : Type}
    (pre n0 tail term after : List α) :
    let flat := pre ++ n0 ++ tail ++ term ++ after
    naiveRemoveNodeDroppingComment flat pre.length (pre.length + (n0 ++ tail ++ term).length) =
      pre ++ after := by
  dsimp only [naiveRemoveNodeDroppingComment, replaceRange]
  have h1 : pre ++ n0 ++ tail ++ term ++ after = pre ++ (n0 ++ tail ++ term ++ after) := by
    rw [append_assoc_eq pre n0 tail]
    rw [append_assoc_eq pre (n0 ++ tail) term]
    rw [append_assoc_eq pre (n0 ++ tail ++ term) after]
  have h2 : pre ++ n0 ++ tail ++ term ++ after = (pre ++ (n0 ++ tail ++ term)) ++ after := by
    rw [h1, ← append_assoc_eq pre (n0 ++ tail ++ term) after]
  have htake : takeN pre.length (pre ++ n0 ++ tail ++ term ++ after) = pre := by
    rw [h1]
    exact takeN_append_exact pre (n0 ++ tail ++ term ++ after)
  have hdrop : dropN (pre.length + (n0 ++ tail ++ term).length)
      (pre ++ n0 ++ tail ++ term ++ after) = after := by
    rw [h2]
    have hlen : (pre ++ (n0 ++ tail ++ term)).length = pre.length + (n0 ++ tail ++ term).length :=
      length_append_eq pre (n0 ++ tail ++ term)
    rw [← hlen]
    exact dropN_append_exact (pre ++ (n0 ++ tail ++ term)) after
  rw [htake, hdrop, append_nil_eq]

#print axioms naiveRemoveNodeDroppingComment_loses_comment

/-- 反例定理 3f: 昇順 `[0, 1]` で隣接 2 ノードを削除すると、`n0` 削除後に添字が詰まって
    期待する `[3]` ではなく `3` を誤削除した `[2]` が残ってしまう。 -/
theorem remove_adjacent_inline_nodes_asc_removes_wrong_node :
    removeAll ([1, 2, 3] : List Nat) [0, 1] = [2] :=
  rfl

#print axioms remove_adjacent_inline_nodes_asc_removes_wrong_node

-- ════════════════════════════════════════════════════════════════
-- 4. KDL v2 文字列エスケープ往復無損失性 (edit/node.rs::quoted_entry)
-- ════════════════════════════════════════════════════════════════

/-- 文字列中の特殊文字（`\0`, `'`, `"`, `\`, `\n`, `\r`, `\t`）。 -/
inductive SpecialChar where
  | nul
  | squote
  | dquote
  | bslash
  | lf
  | cr
  | tab

/-- 入力文字（特殊文字または任意の一般コードポイント）。 -/
inductive InputChar where
  | special (s : SpecialChar)
  | plain (code : Nat)

/-- KDL v2 文字列リテラル内部のエンコード済みトークン列（バックスラッシュ後続を含む）。 -/
inductive EncAtom where
  | bslash
  | escU0
  | escDquote
  | escBslash
  | escN
  | escR
  | escT
  | rawSquote
  | rawZero
  | plain (code : Nat)

/-- 実装 `edit/node.rs::quoted_entry` の KDL v2 文字列エスケープ規則。
    - `\0` は `\u{0}` へ展開（Rust `escape_debug` の `\0` を使わない）
    - `'` はそのまま `'`（KDL v2 は `\'` を禁止）
    - `"` / `\` / `\n` / `\r` / `\t` は標準エスケープ -/
def escapeKdlV2Char : InputChar → List EncAtom
  | InputChar.plain code => [EncAtom.plain code]
  | InputChar.special s =>
    match s with
    | SpecialChar.nul    => [EncAtom.bslash, EncAtom.escU0]
    | SpecialChar.squote => [EncAtom.rawSquote]
    | SpecialChar.dquote => [EncAtom.bslash, EncAtom.escDquote]
    | SpecialChar.bslash => [EncAtom.bslash, EncAtom.escBslash]
    | SpecialChar.lf     => [EncAtom.bslash, EncAtom.escN]
    | SpecialChar.cr     => [EncAtom.bslash, EncAtom.escR]
    | SpecialChar.tab    => [EncAtom.bslash, EncAtom.escT]

def escapeKdlV2 : List InputChar → List EncAtom
  | []      => []
  | c :: cs => escapeKdlV2Char c ++ escapeKdlV2 cs

/-- KDL v2 文字列リテラル内部のアンエスケープ仕様。
    KDL v2 仕様に従い `\0` (`bslash :: rawZero`) および `\'` (`bslash :: rawSquote`) は不正エスケープとして `none` を返す。 -/
def unescapeKdlV2 : List EncAtom → Option (List InputChar)
  | [] => some []
  | a :: t =>
    match a with
    | EncAtom.bslash =>
      match t with
      | [] => none
      | b :: rest =>
        match b with
        | EncAtom.escU0 =>
          match unescapeKdlV2 rest with
          | some r => some (InputChar.special SpecialChar.nul :: r)
          | none   => none
        | EncAtom.escDquote =>
          match unescapeKdlV2 rest with
          | some r => some (InputChar.special SpecialChar.dquote :: r)
          | none   => none
        | EncAtom.escBslash =>
          match unescapeKdlV2 rest with
          | some r => some (InputChar.special SpecialChar.bslash :: r)
          | none   => none
        | EncAtom.escN =>
          match unescapeKdlV2 rest with
          | some r => some (InputChar.special SpecialChar.lf :: r)
          | none   => none
        | EncAtom.escR =>
          match unescapeKdlV2 rest with
          | some r => some (InputChar.special SpecialChar.cr :: r)
          | none   => none
        | EncAtom.escT =>
          match unescapeKdlV2 rest with
          | some r => some (InputChar.special SpecialChar.tab :: r)
          | none   => none
        | EncAtom.bslash    => none
        | EncAtom.rawSquote => none
        | EncAtom.rawZero   => none
        | EncAtom.plain _   => none
    | EncAtom.rawSquote =>
      match unescapeKdlV2 t with
      | some r => some (InputChar.special SpecialChar.squote :: r)
      | none   => none
    | EncAtom.plain code =>
      match unescapeKdlV2 t with
      | some r => some (InputChar.plain code :: r)
      | none   => none
    | EncAtom.escU0     => none
    | EncAtom.escDquote => none
    | EncAtom.escBslash => none
    | EncAtom.escN      => none
    | EncAtom.escR      => none
    | EncAtom.escT      => none
    | EncAtom.rawZero   => none

/-- 比較用: Rust の `char::escape_debug` をそのまま流用した場合の `\0` / `'` エスケープ。 -/
def rustEscapeDebugSpecial : InputChar → List EncAtom
  | InputChar.plain code => [EncAtom.plain code]
  | InputChar.special s =>
    match s with
    | SpecialChar.nul    => [EncAtom.bslash, EncAtom.rawZero]
    | SpecialChar.squote => [EncAtom.bslash, EncAtom.rawSquote]
    | SpecialChar.dquote => [EncAtom.bslash, EncAtom.escDquote]
    | SpecialChar.bslash => [EncAtom.bslash, EncAtom.escBslash]
    | SpecialChar.lf     => [EncAtom.bslash, EncAtom.escN]
    | SpecialChar.cr     => [EncAtom.bslash, EncAtom.escR]
    | SpecialChar.tab    => [EncAtom.bslash, EncAtom.escT]

/-- 補助補題: 1 文字のエスケープ結果の直後に任意列を繋いでも `unescapeKdlV2` は先頭 1 文字を厳密に復元する。 -/
theorem unescapeKdlV2_escapeChar_append (c : InputChar) (rest : List EncAtom) :
    unescapeKdlV2 (escapeKdlV2Char c ++ rest) =
      match unescapeKdlV2 rest with
      | some r => some (c :: r)
      | none   => none := by
  cases c with
  | plain _ => rfl
  | special s => cases s <;> rfl

#print axioms unescapeKdlV2_escapeChar_append

/-- 正定理 4a (KDL v2 文字列エスケープの完全往復無損失性): 任意の文字列 `cs` に対し、
    `escapeKdlV2` 後に `unescapeKdlV2` すると元の `cs` と完全に一致する。 -/
theorem unescapeKdlV2_escapeKdlV2_roundtrip (cs : List InputChar) :
    unescapeKdlV2 (escapeKdlV2 cs) = some cs := by
  induction cs with
  | nil => rfl
  | cons c rest ih =>
    change unescapeKdlV2 (escapeKdlV2Char c ++ escapeKdlV2 rest) = some (c :: rest)
    rw [unescapeKdlV2_escapeChar_append]
    rw [ih]

#print axioms unescapeKdlV2_escapeKdlV2_roundtrip

/-- 反例定理 4b: Rust の `escape_debug` が生成する `\0` は KDL v2 パーサに拒否される。 -/
theorem rustEscapeDebug_nul_rejected_by_kdlv2 :
    unescapeKdlV2 (rustEscapeDebugSpecial (InputChar.special SpecialChar.nul)) = none :=
  rfl

#print axioms rustEscapeDebug_nul_rejected_by_kdlv2

/-- 反例定理 4c: Rust の `escape_debug` が生成する `\'` は KDL v2 パーサに拒否される。 -/
theorem rustEscapeDebug_single_quote_rejected_by_kdlv2 :
    unescapeKdlV2 (rustEscapeDebugSpecial (InputChar.special SpecialChar.squote)) = none :=
  rfl

#print axioms rustEscapeDebug_single_quote_rejected_by_kdlv2

end Gfp.KdlEdit
