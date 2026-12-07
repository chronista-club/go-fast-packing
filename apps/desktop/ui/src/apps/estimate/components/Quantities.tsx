import { createMemo, createSignal, For, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import type { SessionView, SourceRefView } from "../estimate";
import { itemNeedsAttention, type DocumentState } from "../workspace";
import { certainty, quantityCertainty, quantityFlags, recordedQuantity } from "../quantities";
import { strategyChanged } from "../strategy";
interface Props {
  projectId:string;session:SessionView;historical:boolean;archived:boolean;documentStates:DocumentState[];
  selectedId?:string;onSelect:(id:string)=>void;onOpen:(ref:SourceRefView,filename:string)=>void;onAsk:(text:string)=>void;onStep:(step:"assumptions"|"strategy")=>void;
}
export default function Quantities(props:Props) {
  const [filter, setFilter] = createSignal<"all" | "attention">("all");
  const premiseTargets = createMemo(() => new Set(props.session.premise_reviews?.flatMap(r => r.review_item_ids) ?? []));
  const attentionItems = createMemo(() => {
    const targets = premiseTargets();
    return props.session.items.filter(i => itemNeedsAttention(i, targets));
  });
  const shownItems = () => filter() === "attention" ? attentionItems() : props.session.items;
  const id=()=>props.selectedId??props.session.items[0]?.id;
  const item=()=>props.session.items.find(i=>i.id===id());
  const select=(id:string)=>props.onSelect(id);
  const selectedFlags=()=>quantityFlags(props.session.flags,id()??"");
  const otherFlags=()=>props.session.flags.filter(flag=>!props.session.items.some(i=>quantityFlags([flag],i.id).length));
  const reviews=()=>props.session.premise_reviews?.filter(r=>r.review_item_ids.includes(id()??""))??[];
  const unknownScopes=()=>props.session.premise_reviews?.filter(r=>r.scope_unknown)??[];
  const fixed=()=>props.session.strategy?.confirmed;
  const fixedItem=()=>fixed()?.draft.basis.items.find(i=>i.id===id());
  return <section class="estimate-workspace-card estimate-quantities" aria-label="保存数量と根拠">
    <style>{`.estimate-quantities .quantity-targets{display:flex;flex-wrap:wrap;gap:8px;list-style:none;padding:0}.estimate-quantities .quantity-targets button[aria-pressed=true]{outline:2px solid currentColor;outline-offset:2px}.estimate-quantities .quantity-detail{border-top:1px solid var(--color-border-default,#666);margin-top:16px;padding-top:12px}.estimate-quantities .quantity-value{font-size:1.3em;overflow-wrap:anywhere}.estimate-quantities .quantity-text{white-space:pre-wrap;overflow-wrap:anywhere}.estimate-quantities .quantity-fields{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:12px}.estimate-quantities .quantity-fields div{border:1px solid var(--color-border-default,#666);border-radius:6px;padding:12px}.estimate-quantities .quantity-fields dt{font-weight:bold}.estimate-quantities .quantity-fields dd{margin:6px 0 0}.estimate-quantities .quantity-warning{color:var(--color-text-warning,#dfaa61)}.estimate-quantities .quantity-source{margin-block:12px}.estimate-quantities .quantity-actions{display:flex;flex-wrap:wrap;gap:8px}`}</style>
    <div class="estimate-card-head">
      <div>
        <h3>保存数量の対象一覧</h3>
        <p>保存版{props.session.revision}{props.historical?" · 過去版・閲覧専用":""}。選択しても数値・確度・確認待ちは変更しません。</p>
      </div>
      <Show when={props.session.items.length > 0}>
        <div class="estimate-filter-pills" role="group" aria-label="数量対象の絞り込み">
          <CUButton size="s" variant="ghost" aria-pressed={filter() === "all" ? "true" : "false"} onClick={() => setFilter("all")}>すべて ({props.session.items.length})</CUButton>
          <CUButton size="s" variant="ghost" aria-pressed={filter() === "attention" ? "true" : "false"} onClick={() => setFilter("attention")}>要確認・未確定のみ ({attentionItems().length})</CUButton>
        </div>
      </Show>
    </div>
    <Show when={props.session.items.length} fallback={<p>数量の対象明細は未記録です。拾い対象が無いことを意味しません。</p>}>
      <Show when={shownItems().length} fallback={<p>要確認・未確定の対象明細はありません。</p>}>
        <ul class="quantity-targets"><For each={shownItems()}>{i=><li><CUButton size="s" variant="outline" data-quantity-item={i.id} aria-pressed={id()===i.id ? "true" : "false"} onClick={()=>select(i.id)}>{i.category} · {i.name||"名称未記録"}（{i.id}）</CUButton></li>}</For></ul>
      </Show>
      <Show when={item()} fallback={<p role="status">選択対象はこの版にありません。対象一覧から選び直してください。</p>}>{i=><article class="quantity-detail" aria-label="数量の詳細">
        <h4>{i().name||"名称未記録"} <small>対象ID: {i().id}</small></h4><p>{i().category} · {i().spec||"仕様欄は未記録"}</p>
        <p class="quantity-value">{recordedQuantity(i())}</p><p>{quantityCertainty(i())}</p>
        <p>単価の確度: {certainty(i().price_basis?.confidence)}{!i().price_basis?"（単価根拠欄は未記録）":""}。数量の確度とは別に確認します。</p>
        <p>明細数量に対する未算定・対象外の状態は未記録です。保存値0やメモの文言から状態を判定しません。</p>
        <dl class="quantity-fields"><For each={["モデル・数量式","入力寸法・単位","控除と重複相手","独立した数量検算"]}>{label=><div><dt>{label}</dt><dd>構造化記録なし</dd></div>}</For></dl>
        <p>この明細数量に結び付く構造化記録はありません。下の試算候補とは別に扱い、根拠メモの式・寸法・検算も自動解釈しません。</p>
        <h5>根拠メモ（保存された原文）</h5><p class="quantity-text">{i().note||"根拠メモは未記録です。"}</p>
        <h5>数量の出典</h5><p>読取履歴未記録。表示するPDFはこの案の保存版{props.session.revision}に固定します。</p>
        <Show when={i().sources.length} fallback={<p>出典欄は未記録です。メモの図番から資料を推測しません。</p>}><For each={i().sources}>{ref=>{
          const doc=()=>props.session.documents.find(d=>d.id===ref.document_id);
          const state=()=>props.documentStates.find(d=>d.document_id===ref.document_id);
          const pageValid=()=>Number.isSafeInteger(ref.page)&&ref.page>=1;
          return <div class="quantity-source"><p>{doc()?.filename||ref.document_id} · p{ref.page} · {ref.drawing_no||"図番未記録"}</p>
            <Show when={!doc()}><p class="quantity-warning">出典資料の参照先がありません。</p></Show>
            <Show when={!pageValid()}><p class="quantity-warning">出典ページが不正です。</p></Show>
            <Show when={ref.region}><p>出典領域: {JSON.stringify(ref.region)}</p></Show><Show when={ref.note}><p class="quantity-text">出典メモ: {ref.note}</p></Show>
            <p>採用PDF: {!doc()?"資料参照不明":state()?.adopted==="available"?"保存内容との一致を確認":state()?.adopted==="unavailable"?"不足・未取得・不一致":props.archived?"保管参照あり・実体未確認":"保管参照未記録"}</p>
            <Show when={state()?.adopted_error}><p role="status">{state()?.adopted_error}</p></Show>
            <Show when={doc()}><CUButton size="s" variant="outline" disabled={!props.archived||!pageValid()||state()?.adopted==="unavailable"} onClick={()=>props.onOpen(ref,doc()!.filename)}>数量の出典を開く</CUButton></Show>
          </div>;
        }}</For></Show>
        <h5>前提と要確認</h5>
        <Show when={reviews().length} fallback={<p>この対象に紐づく前提の要確認は記録されていません。確認済みを意味しません。</p>}><p class="quantity-warning">前提の採用・訂正により要確認</p><ul><For each={reviews()}>{r=><li>{props.session.premises?.find(p=>p.id===r.premise_id)?.draft.title||r.premise_id}</li>}</For></ul></Show>
        <Show when={unknownScopes().length}><p class="quantity-warning">影響範囲不明の前提が{unknownScopes().length}件あります。この数量への適用は未特定です。</p></Show>
        <h5>保存版の対象別チェック</h5><Show when={selectedFlags().length} fallback={<p>数量関連欄に紐づく指摘はありません。数量検算の記録ではありません。</p>}><ul><For each={selectedFlags()}>{flag=><li>{flag.message} <small>（{flag.check}）</small></li>}</For></ul></Show>
        <h5>作業基準との関係</h5><Show when={fixed()} fallback={<p>確定した作業基準は未記録です。</p>}>{c=><>
          <p>確定版{c().revision} · 基準の保存版{c().draft.saved_revision}</p><p>{fixedItem()?`基準の対象一覧に含まれる: ${fixedItem()!.name||fixedItem()!.id}`:"基準の対象一覧には含まれていません。"}</p>
          <p class="quantity-text">{c().draft.content.summary}</p>
          <Show when={strategyChanged(props.session.strategy_review?.confirmed)}><p class="quantity-warning">作業基準は要見直しです（案全体の上流比較）。確定基準は保持されています。</p></Show>
          <Show when={!props.session.strategy_review?.confirmed}><p>作業基準の比較結果は未取得です。</p></Show>
        </>}</Show><p>この数量を計算した際の基準への依存参照は未記録です。対象一覧にあることだけでは、この基準で算定した証拠になりません。</p>
        <div class="quantity-actions"><CUButton size="s" variant="ghost" onClick={()=>props.onStep("assumptions")}>前提整理で確認</CUButton><CUButton size="s" variant="ghost" onClick={()=>props.onStep("strategy")}>方針まとめで確認</CUButton><CUButton size="s" variant="outline" onClick={()=>props.onAsk(`対象: ${i().name||i().id}（対象ID: ${i().id}）\n保存数量: ${recordedQuantity(i())}\n${quantityCertainty(i())}\n根拠メモ: ${i().note||"未記録"}\n構造化されたモデル/式/入力/控除/検算は未記録。\n\nこの数量の根拠と不足を確認したい。数値や確度はまだ変更しないで。`)}>この数量を相談する</CUButton></div>
      </article>}</Show>
    </Show>
    <details aria-label="対象非特定のチェック"><summary>案全体・対象を直接特定しないチェック（{otherFlags().length}件）</summary><p>選択した数量の検算結果とは限りません。</p><ul><For each={otherFlags()}>{flag=><li>{flag.message}<Show when={flag.field}><small>（参照欄: {flag.field}）</small></Show></li>}</For></ul></details>
  </section>;
}
