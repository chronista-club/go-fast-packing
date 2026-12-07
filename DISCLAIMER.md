# 専門領域に関する免責事項 / Domain-Specific Disclaimer (Architecture, Cost Estimation & Building Law)

**株式会社エニークリエイティブ / ANYCREATIVE Inc.**

本ソフトウェア（**Go Fast Packing (GFP)** および同梱の `gfp-app`・`gfp-plan`・`gfp-estimate`・`gfp-law`・関連クレート一式）を実務または学習・検証で利用する前に、[`LICENSE`](LICENSE)（Apache License 2.0 第 7 条・第 8 条）に加えて以下の重要事項を必ずご確認ください。

---

## 日本語（Japanese）

### 1. 補助ツールとしての位置づけ（建築士法・設計責任の非代替）
本ソフトウェアは、作図・数量拾い・積算整理・法令検索を支援する**補助ツール**です。
* 建築士法に基づく建築士（一級・二級・木造建築士）その他の有資格者による設計・工事監理・構造計算・法適合確認を代替するものではありません。
* 本ソフトウェアが出力する図面文書（`.gfp`）、描画（SVG / PNG / 3D / GLB）、清書 PDF、DXF、積算数量・単価・見積 CSV、および法令検索結果について、**建築基準法・消防法・自治体条例その他の法令への適合性、構造安全性、施工可能性、および積算数値の正確性・網羅性を一切保証しません**。

### 2. 実務使用前の人間（有資格者・責任者）による全数確認義務
本ソフトウェアおよび接続された Agent（外部 LLM）が生成・編集・抽出したあらゆる成果物を、見積提出・受発注契約・建築確認申請・実施設計・施工等の実務に使用する場合は、**必ず利用者自身の責任において、建築士・積算責任者等の専門家が原図・現地実測値・最新の官報／公式法令集と全数照合および検算を行ってください**。

### 3. Agent（外部 LLM）および図面読取の誤りに関する免責
* 手書きスケッチ・写真・PDF 図面からの寸法読取、縮尺推定、小数点や文字の抽出、および Agent の推論には、**読み違い・計算誤り・拾い漏れ・架空値の混入（ハルシネーション）** が含まれる可能性があります。
* 法令検索エンジン（`gfp-law`）が参照するコーパスには、法改正・施行日・告示・自治体固有条例の未反映やタイムラグが含まれる場合があります。
* 本ソフトウェアまたは Agent の出力に依拠したことによって生じた施工不良、手戻り、資材過不足、工期遅延、確認申請の不適合、見積誤り・赤字受注、第三者との紛争その他の物理的・経済的損害について、著作権者および貢献者は、法理論のいかんを問わず一切の責任を負いません。

---

## English

### 1. Decision-Support Tool Only — Not Professional Architectural or Engineering Advice
Go Fast Packing (GFP) and its companion MCP servers (`gfp-plan`, `gfp-estimate`, `gfp-law`) are **auxiliary productivity tools** for drafting, quantity takeoff, cost estimation, and legal text lookup.
* This software **does not** replace licensed architects, structural/MEP engineers, quantity surveyors, or legal professionals.
* Nothing generated, validated, rendered, or exported by this software (`.gfp`, SVG, PNG, 3D/GLB, scale PDF, DXF, CSV estimates, or statutory citations) constitutes certified architectural drawings, structural safety verification, building-code compliance certification, or a binding construction cost guarantee.

### 2. Mandatory Human Verification Before Real-World Use
Before using any drawing, dimension, area, quantity, unit price, estimate, or statutory reference in bidding, contracts, permit applications, or physical construction, **qualified human professionals must independently verify and recalculate every figure against original source documents, field measurements, and official building codes/ordinances**.

### 3. No Liability for Agent / LLM Errors or Physical & Financial Damages
* Connected external Agents (LLMs) and PDF/image extraction routines may misread handwriting, scale ratios, decimal points, or scope boundaries, and may omit required items or produce inaccurate outputs.
* Statutory corpora used by `gfp-law` may lag behind recent amendments, technical notifications, or local municipal ordinances.
* In addition to Sections 7 and 8 of the [Apache License, Version 2.0](LICENSE), in no event shall ANYCREATIVE Inc. or any contributor be liable for construction defects, structural failures, rework, schedule delays, regulatory non-compliance, underbidding/overbidding losses, or any other physical, personal, or commercial damages arising from the use of this software.
