/**
 * DeliveryScreen — 共通パッケージ「成果品・納品」（screen: "delivery"、spec/design 38・39 単位 4）。
 *
 * CAD の清書物一覧・清書依頼（`plan_export`）と、積算の条件付き確認版 CSV 出力（`review_export` IPC）・
 * 出力済み納品台帳（`GFP/estimate/deliveries.jsonl`）を一つの共通画面から扱えるようにする。
 * ファイルや出力履歴の存在を検収済み・承認済みとは扱わない。
 */
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { CUButton } from "@chronista-club/creo-ui/controls";
import { requestId } from "../../integrations/agent-chat/ai-settings";
import { currentDocument, formatUpdated, type PlanView } from "../../apps/cad/plan";
import { EXPORT_FORMATS, exportLabel, stepPrompt } from "../../apps/cad/workspace";
import { sameCalculation as same } from "../../apps/estimate/calculation";
import type { ConfirmationState } from "../../apps/estimate/confirmations";
import type { PhaseFacts } from "../../apps/estimate/phases";
import type { ReviewState, SavedSource } from "../../apps/estimate/reviews";
import {
  deliveryExportPrompt,
  deliveryMessage,
  estimateCsvPrompt,
  formatSize,
  resolveDeliverySessionId,
} from "../delivery";

type Props = {
  projectId: string;
  projectName: string;
  plan: PlanView;
  facts: PhaseFacts;
  selectedSessionId: string | null;
  onSelectSession: (sessionId: string | null) => void;
  onOpenCadExport: () => void;
  onOpenEstimateReview: (sessionId: string | null) => void;
  onAsk: (text: string) => boolean;
};

interface ReadAttempt {
  project_id: string;
  session_id: string;
  request_id: string;
}

interface ExportAttempt extends ReadAttempt {
  version_id: string;
  source: SavedSource;
  target: ConfirmationState["target"];
}

interface ReviewLocal {
  state: ReviewState | null;
  pending: ReadAttempt | null;
  exporting: ExportAttempt | null;
  busy: boolean;
  error: string;
  message: string;
}

const blankLocal = (): ReviewLocal => ({
  state: null,
  pending: null,
  exporting: null,
  busy: false,
  error: "",
  message: "",
});

const yen = (n: number) => n.toLocaleString("ja-JP");

export default function DeliveryScreen(props: Props) {
  const [askStatus, setAskStatus] = createSignal("");
  const [locals, setLocals] = createSignal<Record<string, ReviewLocal>>({});
  const timers = new Map<string, ReturnType<typeof setTimeout>>();

  const activeSessionId = createMemo(() =>
    resolveDeliverySessionId(props.facts.sessions, props.selectedSessionId),
  );
  const selectedSession = createMemo(() =>
    props.facts.sessions.find(s => s.id === activeSessionId()) ?? null,
  );
  const key = createMemo(() => JSON.stringify([props.projectId, activeSessionId()]));
  const local = () => locals()[key()] ?? blankLocal();
  const change = (patch: Partial<ReviewLocal>, target = key()) =>
    setLocals(all => ({ ...all, [target]: { ...(all[target] ?? blankLocal()), ...patch } }));

  const arm = (target: string, id: string) => {
    clearTimeout(timers.get(target));
    timers.set(
      target,
      setTimeout(() => {
        const l = locals()[target];
        if ([l?.pending?.request_id, l?.exporting?.request_id].includes(id)) {
          change(
            {
              busy: false,
              pending: null,
              exporting: null,
              error: "結果を確認できませんでした。読み直してください。",
            },
            target,
          );
        }
      }, 30_000),
    );
  };

  const readReviews = () => {
    const sessionId = activeSessionId();
    if (!window.ipc || !sessionId) return;
    const pending: ReadAttempt = {
      project_id: props.projectId,
      session_id: sessionId,
      request_id: requestId(),
    };
    change({ pending, busy: true, error: "" });
    arm(key(), pending.request_id);
    window.ipc.postMessage(
      JSON.stringify({
        kind: "pane",
        cmd: {
          type: "review_read",
          project_id: pending.project_id,
          session_id: pending.session_id,
          request_id: pending.request_id,
          query: { kind: "current" },
        },
      }),
    );
  };

  const exportReviewCsv = (versionId: string, source: SavedSource) => {
    const sessionId = activeSessionId();
    const st = local().state;
    if (!window.ipc || !sessionId || !st || local().busy) return;
    const exporting: ExportAttempt = {
      project_id: props.projectId,
      session_id: sessionId,
      request_id: requestId(),
      version_id: versionId,
      source,
      target: st.target,
    };
    change({ exporting, busy: true, error: "", message: "" });
    arm(key(), exporting.request_id);
    window.ipc.postMessage(
      JSON.stringify({
        kind: "pane",
        cmd: {
          type: "review_export",
          project_id: exporting.project_id,
          session_id: exporting.session_id,
          request_id: exporting.request_id,
          version_id: exporting.version_id,
        },
      }),
    );
  };

  const onReviewRead = (event: Event) => {
    const reply = (event as CustomEvent).detail;
    if (!reply) return;
    const entry = Object.entries(locals()).find(
      ([, l]) =>
        l.pending &&
        l.pending.request_id === reply.request_id &&
        l.pending.project_id === reply.project_id &&
        l.pending.session_id === reply.session_id,
    );
    if (!entry) return;
    const [target, l] = entry;
    clearTimeout(timers.get(target));
    const a = l.pending!;
    if (target !== key()) {
      change({ pending: null, busy: false }, target);
      return;
    }
    if (reply.error) {
      change({ pending: null, busy: false, error: String(reply.error) }, target);
      return;
    }
    const state = reply.state as ReviewState | null;
    if (!state || state.target?.session_id !== a.session_id) {
      change({
        pending: null,
        busy: false,
        error: "確認結果の対象が一致しません。読み直してください。",
      }, target);
      return;
    }
    change({ pending: null, busy: false, error: "", state }, target);
  };

  const onReviewExported = (event: Event) => {
    const reply = (event as CustomEvent).detail;
    if (!reply) return;
    const entry = Object.entries(locals()).find(
      ([, l]) =>
        l.exporting &&
        l.exporting.request_id === reply.request_id &&
        l.exporting.project_id === reply.project_id &&
        l.exporting.session_id === reply.session_id &&
        l.exporting.version_id === reply.version_id,
    );
    if (!entry) return;
    const [target, l] = entry;
    clearTimeout(timers.get(target));
    const a = l.exporting!;
    const r = reply.receipt;
    if (reply.error) {
      change({ exporting: null, busy: false, error: String(reply.error) }, target);
      return;
    }
    if (!r || !same(r.target, a.target) || r.version_id !== a.version_id || !same(r.source, a.source)) {
      change({ exporting: null, busy: false, error: "出力結果の確認版が一致しません。" }, target);
      return;
    }
    change(
      {
        exporting: null,
        busy: false,
        error: "",
        message: `確認版のCSVを出力しました: ${r.path}`,
      },
      target,
    );
  };

  const onEstimateChanged = (event: Event) => {
    const detail = (event as CustomEvent<{ project_id?: string }>).detail;
    if (detail?.project_id === props.projectId && activeSessionId() && !local().busy) {
      readReviews();
    }
  };

  window.addEventListener("gfp:review-read", onReviewRead);
  window.addEventListener("gfp:review-exported", onReviewExported);
  window.addEventListener("gfp:estimate", onEstimateChanged);
  onCleanup(() => {
    window.removeEventListener("gfp:review-read", onReviewRead);
    window.removeEventListener("gfp:review-exported", onReviewExported);
    window.removeEventListener("gfp:estimate", onEstimateChanged);
    for (const t of timers.values()) clearTimeout(t);
  });

  createEffect(
    key,
    () => {
      setAskStatus("");
      if (activeSessionId()) readReviews();
    },
  );

  let planSelect: HTMLSelectElement | undefined;
  createEffect(
    () => [props.facts.sessions, activeSessionId()] as const,
    ([, id]) => {
      if (planSelect) planSelect.value = id ?? "";
    },
  );

  const ask = (
    prompt: string,
    target?: { documentPath?: string | null; sessionId?: string | null },
  ) => {
    const inserted = props.onAsk(
      deliveryMessage(prompt, props.projectId, {
        documentPath:
          target?.documentPath !== undefined
            ? target.documentPath
            : (currentDocument(props.plan)?.path ?? null),
        sessionId:
          target?.sessionId !== undefined ? target.sessionId : activeSessionId(),
      }),
    );
    setAskStatus(
      inserted
        ? "相談文をチャットの入力欄に入れました。内容を確認して送信してください。"
        : "入力中の文章を残しています。送信または整理してから、もう一度相談文を入れられます。",
    );
  };

  return (
    <section class="delivery-workspace" aria-label="成果品・納品">
      <header class="estimate-workspace-heading">
        <div>
          <span class="workflow-eyebrow">{props.projectName}</span>
          <h1>成果品・納品</h1>
        </div>
      </header>
      <p class="estimate-workspace-muted">
        この案件の CAD 清書物と積算の確認版 CSV 出力・納品台帳をまとめて扱います。ファイルや出力履歴が一覧にあることは、検収済み・承認済みを意味しません。
      </p>
      <Show when={askStatus()}>
        <p class="cad-ask-status" role="status">
          {askStatus()}
        </p>
      </Show>

      {/* 1. CAD の清書物（spec 39 単位 4） */}
      <section class="cad-workspace-card" aria-label="CADの清書物">
        <div class="estimate-step-heading">
          <div>
            <p class="workflow-eyebrow">CAD · 清書物</p>
            <h3>図面文書の清書物（PDF / DXF / GLB）</h3>
          </div>
          <CUButton variant="outline" size="s" onClick={() => props.onOpenCadExport()}>
            CADの清書STEPを開く
          </CUButton>
        </div>
        <Show when={props.plan.error}>
          {err => (
            <p class="sources-error" role="alert">
              図面文書を読めません: {err()}
            </p>
          )}
        </Show>
        <Show
          when={props.plan.documents.length > 0}
          fallback={
            <>
              <p>図面文書（plan.gfp）はまだありません。CAD パッケージで図面を作成してから清書します。</p>
              <div class="cad-workspace-actions">
                <CUButton
                  variant="outline"
                  size="s"
                  onClick={() => ask(stepPrompt("export"), { documentPath: null })}
                >
                  CADで清書を相談する
                </CUButton>
              </div>
            </>
          }
        >
          <For each={props.plan.documents}>
            {doc => (
              <article class="delivery-document-block">
                <p class="cad-workspace-document">
                  <code>{doc.path}</code>
                  <span>更新 {formatUpdated(doc.mtime_ms)}</span>
                </p>
                <Show
                  when={(doc.exports ?? []).length > 0}
                  fallback={<p>まだ書き出していません。</p>}
                >
                  <ul>
                    <For each={doc.exports ?? []}>
                      {e => (
                        <li>
                          <strong>{exportLabel(e.kind)}</strong> <code>{e.path}</code>{" "}
                          <small>
                            更新 {formatUpdated(e.mtime_ms)} · {formatSize(e.size)}
                          </small>
                        </li>
                      )}
                    </For>
                  </ul>
                  <small>
                    GFP 直下の同名ファイルを並べたもの。今の図面文書から作られた保証や、検収・承認の記録ではありません。
                  </small>
                </Show>
                <div class="cad-workspace-actions">
                  <For each={EXPORT_FORMATS}>
                    {f => (
                      <CUButton
                        variant="outline"
                        size="s"
                        onClick={() =>
                          ask(deliveryExportPrompt(doc.path, f.kind), {
                            documentPath: doc.path,
                          })
                        }
                      >
                        {f.label}を書き出す
                      </CUButton>
                    )}
                  </For>
                </div>
              </article>
            )}
          </For>
        </Show>
      </section>

      {/* 2. 積算の成果品と確認版 CSV 出力（spec 38 受入条件 2・5） */}
      <section class="estimate-workspace-card" aria-label="積算の成果品と確認版出力">
        <div class="estimate-step-heading">
          <div>
            <p class="workflow-eyebrow">積算 · 確認版とCSV出力</p>
            <h3>積算の確認版CSV出力</h3>
          </div>
          <CUButton
            variant="outline"
            size="s"
            onClick={() => props.onOpenEstimateReview(activeSessionId())}
          >
            積算の見積確認STEPを開く
          </CUButton>
        </div>
        <Show
          when={props.facts.sessions.length > 0}
          fallback={<p>この案件には保存された積算案がまだありません。</p>}
        >
          <div class="cad-trace-form">
            <label class="estimate-workspace-plan">
              出力する積算案
              <select
                ref={el => (planSelect = el)}
                aria-label="出力する積算案"
                value={activeSessionId() ?? ""}
                onChange={e => props.onSelectSession(e.currentTarget.value || null)}
              >
                <For each={props.facts.sessions}>
                  {s => (
                    <option value={s.id}>
                      {s.project_name || "名称未設定"} · 版{s.revision}（明細 {s.item_count} 行 / 要確定{" "}
                      {s.pending_confirmations} 行）
                    </option>
                  )}
                </For>
              </select>
            </label>
            <CUButton
              variant="ghost"
              size="s"
              disabled={local().busy}
              onClick={readReviews}
            >
              確認版一覧を読み直す
            </CUButton>
          </div>
          <Show when={local().busy}>
            <p role="status">処理中…</p>
          </Show>
          <Show when={local().error}>
            <p class="sources-error" role="alert">
              {local().error}
            </p>
          </Show>
          <Show when={local().message}>
            <p role="status">{local().message}</p>
          </Show>
          <Show
            when={(local().state?.versions.length ?? 0) > 0}
            fallback={
              <Show when={!local().busy}>
                <p>
                  この積算案に記録された条件付き確認版はまだありません。積算の見積確認STEPで確認版を記録するか、下のボタンから現在の保存版のCSV出力をチャットで頼めます。
                </p>
              </Show>
            }
          >
            <ul>
              <For each={local().state?.versions ?? []}>
                {v => (
                  <li>
                    <strong>{v.input.name}</strong> · 元保存版 {v.source.revision} · 確認者の入力記録:{" "}
                    {v.input.reviewer} · 範囲: {v.input.scope} · 合計 {yen(v.summary.total)} 円（明細{" "}
                    {v.summary.rows.length} 行 / 未解決 {v.summary.issues.length} 件）
                    <CUButton
                      size="s"
                      disabled={local().busy}
                      onClick={() => exportReviewCsv(v.id, v.source)}
                    >
                      この確認版をCSVへ出力
                    </CUButton>
                    <small>
                      確認版ID: {v.id} · 保存版ハッシュ: {v.source.sha256}（{v.source.size} bytes）
                    </small>
                  </li>
                )}
              </For>
            </ul>
          </Show>
          <Show when={selectedSession()}>
            {s => (
              <div class="cad-workspace-actions">
                <CUButton
                  variant="outline"
                  size="s"
                  onClick={() => ask(estimateCsvPrompt(s()), { sessionId: s().id })}
                >
                  現在の積算案のCSV出力をチャットで頼む
                </CUButton>
              </div>
            )}
          </Show>
        </Show>
      </section>

      {/* 3. 納品台帳（出力済み積算 CSV 履歴） */}
      <section class="estimate-workspace-card" aria-label="納品台帳">
        <p class="workflow-eyebrow">GFP/estimate/deliveries.jsonl</p>
        <h3>納品台帳（出力済み積算CSV履歴）</h3>
        <Show
          when={props.facts.deliveries.length > 0}
          fallback={<p>納品台帳の記録はまだありません。</p>}
        >
          <ul>
            <For each={props.facts.deliveries}>
              {d => {
                const session = () => props.facts.sessions.find(s => s.id === d.session_id) ?? null;
                return (
                  <li>
                    <code>{d.path ?? "(置き場不明)"}</code> · 積算案:{" "}
                    <strong>{session()?.project_name || d.session_id}</strong> ·{" "}
                    {d.revision != null ? `版${d.revision}` : "版未記録"}
                    <Show
                      when={
                        session() != null &&
                        d.revision != null &&
                        d.revision !== session()!.revision
                      }
                    >
                      <span>（現在の保存版は 版{session()!.revision}）</span>
                    </Show>{" "}
                    <small>
                      出力日時 {d.delivered_at.slice(0, 16).replace("T", " ")} · {formatSize(d.size)}
                    </small>
                  </li>
                );
              }}
            </For>
          </ul>
          <small>
            GFP/estimate/deliveries.jsonl に記録された出力履歴です。検収済み・承認済みを意味しません。
          </small>
        </Show>
      </section>
    </section>
  );
}
