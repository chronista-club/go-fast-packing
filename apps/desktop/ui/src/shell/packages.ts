/**
 * 画面の入口と提供区分（spec/design 38）。共通4機能と専門6パッケージをここだけで定義する。
 * Scene/Pane の配置や、利用権限の判定を表すものではない（design 22・38）。画面IDは保存済み画面の復元に使う。
 */
import type { ScreenKind } from "../apps/estimate/phases";

export const TIERS = [
  { tier: "common", label: "共通" },
  { tier: "specialized", label: "専門パッケージ" },
] as const;

export type Tier = typeof TIERS[number]["tier"];

export const SCREENS = [
  { screen: "project", tier: "common", label: "案件ホーム", shortLabel: "ホーム", workflowOrder: 0, ready: true, description: "案件の概要と作業の進み具合を確認します。" },
  { screen: "sources", tier: "common", label: "資料", shortLabel: "資料", workflowOrder: 1, ready: true, description: "図面や参考資料を探して確認します。" },
  { screen: "drawing-review", tier: "common", label: "図面レビュー", ready: false, description: "図面の照合と確認事項を扱います。" },
  { screen: "delivery", tier: "common", label: "成果品・納品", shortLabel: "成果品・納品", workflowOrder: 4, ready: true, description: "案件の成果品の出力と納品をまとめます。" },
  { screen: "estimate-v2", tier: "specialized", label: "積算", shortLabel: "積算", workflowOrder: 3, ready: true, description: "資料・条件・数量・金額を積算案ごとに確認します。" },
  { screen: "cad", tier: "specialized", label: "CAD", shortLabel: "CAD", workflowOrder: 2, ready: true, description: "図面と作業タスクを確認します。" },
  { screen: "bim-cim", tier: "specialized", label: "BIM/CIM", ready: false, description: "建築・土木の情報モデルを扱うパッケージです。" },
  { screen: "model", tier: "specialized", label: "3Dモデリング", ready: false, description: "立体モデルを検討するパッケージです。" },
  { screen: "survey", tier: "specialized", label: "測量・造成", ready: false, description: "測量資料と造成計画を扱うパッケージです。" },
  { screen: "site", tier: "specialized", label: "現場", ready: false, description: "現場の記録と確認事項を扱うパッケージです。" },
] as const satisfies readonly { screen: string; tier: Tier; label: string; shortLabel?: string; workflowOrder?: number; ready: boolean; description: string }[];

export type ScreenEntry = typeof SCREENS[number];
export type EntryScreen = ScreenEntry["screen"];

/** 旧積算入口と5工程の画面は、積算パッケージの選択として示す。 */
const ESTIMATE_SCREENS: readonly string[] = ["estimate-tool", "extract", "estimate", "refine", "deliver"];

/** 現在画面だけから選択中の入口を導く。 */
export function screenEntry(screen: ScreenKind): ScreenEntry | undefined {
  const entry = ESTIMATE_SCREENS.includes(screen) ? "estimate-v2" : screen;
  return SCREENS.find(e => e.screen === entry);
}
