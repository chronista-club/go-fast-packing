import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Show,
} from "solid-js";
import type { JSX } from "@solidjs/web";
import {
  ENGINE_IDS,
  engineLabel,
  type EngineId,
} from "../../integrations/agent-chat/echoes";
import type { SettingsState } from "../../integrations/agent-chat/ai-settings";
import { THEMES, themeAttribute } from "../../shared/theme";

export default function AiSettings(props: {
  open: boolean;
  storage?: JSX.Element;
  tools?: JSX.Element;
  integrations?: JSX.Element;
  state: SettingsState;
  onClose: () => void;
  onSave: (engine: EngineId) => void;
  onReload: () => void;
  /** 表示中のテーマ。選ぶとその場で反映する（Agent の選択の保存とは別）。 */
  theme: string;
  onTheme: (theme: string) => void;
  onAppearance: () => void;
}) {
  let dialog!: HTMLDialogElement;
  const [choice, setChoice] = createSignal<EngineId>("claude");
  const savedEngine = createMemo(() => props.state.engine);
  createEffect(
    () => [props.open, savedEngine()] as const,
    ([open, engine]) => {
      if (open) {
        setChoice(engine ?? "claude");
        if (!dialog.open) dialog.showModal();
      } else if (dialog.open) dialog.close();
    },
  );
  return (
    <dialog
      ref={dialog}
      class="ai-settings-dialog"
      onCancel={props.onClose}
      aria-labelledby="ai-settings-title"
    >
      <header>
        <h2 id="ai-settings-title">アプリの設定</h2>
        <button onClick={props.onClose} aria-label="設定を閉じる">
          閉じる
        </button>
      </header>
      <section class="app-settings-section" aria-labelledby="app-settings-storage">
        <h3 id="app-settings-storage">ストレージ</h3>{props.storage}
      </section>
      <section class="app-settings-section" aria-labelledby="app-settings-tools">
        <h3 id="app-settings-tools">ツール</h3>{props.tools}
      </section>
      <section class="app-settings-section" aria-labelledby="app-settings-integrations">
        <h3 id="app-settings-integrations">連携</h3>{props.integrations}
      </section>
      <section class="app-settings-section" aria-labelledby="app-settings-display">
      <h3 id="app-settings-display">表示</h3>
      <fieldset class="theme-choices">
        <legend>テーマ</legend>
        <div class="theme-grid">
          <For each={THEMES}>
            {(theme) => (
              <label class="theme-choice">
                <input
                  type="radio"
                  name="theme"
                  value={theme.id}
                  checked={props.theme === theme.id}
                  onChange={() => props.onTheme(theme.id)}
                />
                {/* 見本はそのテーマの data-theme を持たせ、tokens.css の実際の色で描く（直書きしない）。 */}
                <span class="theme-swatch" data-theme={themeAttribute(theme.id)} aria-hidden="true">
                  <i class="primary" />
                  <i class="secondary" />
                </span>
                <span class="theme-choice-text">
                  <strong>{theme.label}</strong>
                  <small>{theme.hint}</small>
                </span>
              </label>
            )}
          </For>
        </div>
        <small>選ぶとすぐ反映し、このPCに保存します。</small>
        <Show when={props.state.themePending}><small role="status"> 保存中…</small></Show>
        <Show when={props.state.themeError}><p class="sources-error" role="alert">{props.state.themeError}</p></Show>
      </fieldset>
      <button onClick={props.onAppearance}>GFPエディタを開く</button>
      </section>
      <section class="app-settings-section" aria-labelledby="app-settings-ai">
      <h3 id="app-settings-ai">Agent</h3>
      <fieldset
        disabled={props.state.pending != null || props.state.engine == null}
      >
        <legend>使用する Agent</legend>
        <For each={ENGINE_IDS}>
          {(engine) => (
            <label class="ai-choice">
              <input
                type="radio"
                name="preferred-ai"
                checked={choice() === engine}
                onChange={() => setChoice(engine)}
              />
              <span>{engineLabel(engine)}</span>
              <small>
                {props.state.installed?.[engine]
                  ? "このPCで検出済み"
                  : "このPCでは未検出"}
              </small>
            </label>
          )}
        </For>
      </fieldset>
      <p>
        既存の案件でも、次の送信から選んだ Agent を使います。処理中の会話は完了までそのまま続きます。
      </p>
      <p>
        Agent が変わると新しい会話が始まります。資料と積算データは引き続き使え、前の会話は「会話履歴」から読めます。
      </p>
      <p class="ai-settings-note">
        それぞれの Agent を使うには、このPCへのCLIの導入とログインが必要です。検出済みでもログイン状態は会話開始時に確認されます。
      </p>
      <Show when={props.state.error}>
        <p class="sources-error" role="alert">
          {props.state.error}
        </p>
      </Show>
      <footer>
        <button disabled={props.state.pending != null} onClick={props.onReload}>
          再確認
        </button>
        <button
          disabled={props.state.pending != null || props.state.engine == null}
          onClick={() => props.onSave(choice())}
        >
          {props.state.pending != null ? "確認中…" : "保存"}
        </button>
      </footer>
      <Show
        when={
          props.state.engine != null &&
          !props.state.pending &&
          !props.state.error
        }
      >
        <p class="ai-settings-note">
          現在の設定: {props.state.engine ? engineLabel(props.state.engine) : ""}
        </p>
      </Show>
      </section>
      <section class="app-settings-section" aria-labelledby="app-settings-legal">
        <h3 id="app-settings-legal">免責事項・ライセンス</h3>
        <p class="ai-settings-note">
          本ソフトウェアおよび接続された Agent の出力（図面・数量・積算・法令検索）は作図・積算の補助資料であり、建築基準法等の法適合性・構造安全性・数値の正確性を保証しません。見積提出・契約・確認申請・施工等の実務に使用する前に、必ず有資格者・責任者が原図および最新法令と全数照合・検算してください（詳細は同梱の DISCLAIMER.md を参照）。
        </p>
        <p class="ai-settings-note">
          Go Fast Packing (GFP) — Copyright 2026 ANYCREATIVE Inc. / Licensed under Apache License, Version 2.0. 派生ソフトウェアを配布する際は NOTICE ファイルに基づく帰属表示を含めてください。
        </p>
      </section>
    </dialog>
  );
}
