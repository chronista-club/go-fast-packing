import { TIERS, type ScreenEntry } from "../packages";
import type { ScreenKind } from "../../apps/estimate/phases";

/** 未実装の画面は準備中と示し、案件ホーム・資料へ戻れる入口を置く。共通機能を専門パッケージとして案内しない（spec 38）。 */
export default function PackageEntry(props: {
  entry: ScreenEntry;
  projectName: string;
  onNavigate: (screen: ScreenKind) => void;
}) {
  const tier = () => TIERS.find(t => t.tier === props.entry.tier)!.label;
  return <section class="package-entry" aria-label={props.entry.label}>
    <span class="workflow-eyebrow">{props.projectName}</span>
    <h1>{props.entry.label}</h1>
    <p><span class="package-entry-tier">{tier()}</span> <span class="package-entry-status">準備中</span></p>
    <p>{props.entry.description}</p>
    <p>{props.entry.tier === "common"
      ? "この機能はまだ利用できません。案件ホーム・資料と継続チャットは使えます。"
      : "専用の作業機能はまだ利用できません。案件の資料と継続チャットは共通で使えます。"}</p>
    <nav class="workflow-nav" aria-label="共通画面へ戻る">
      <button onClick={() => props.onNavigate("project")}>案件ホームへ</button>
      <button onClick={() => props.onNavigate("sources")}>資料を開く</button>
    </nav>
  </section>;
}
