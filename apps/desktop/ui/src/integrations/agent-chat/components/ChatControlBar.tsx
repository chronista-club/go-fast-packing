/**
 * ChatControlBar — 3 エンジン（Claude / Codex / Gemini）共通のモデル・思考の深さ・権限設定バー（design 44 §1.6）。
 *
 * `placement`（`"composer" | "header"`）によって下部（入力欄内）にも上部（ヘッダ直下）にもそのまま配置でき、
 * パートナーヒアリングや利用者の好みに応じてワンクリックで上下を移動できる。
 */
import { For, Show } from "solid-js";
import { CodexSettingsControls } from "@chronista-club/agent-chat/codex-settings";
import CodexPermissions from "./CodexPermissions";
import {
  agyChoiceLabel,
  agyOptionLabel,
  MODEL_OPTIONS,
  PERMISSION_MODE_OPTIONS,
  type AgyConfigView,
  type ChatControlPlacement,
  type ChatState,
  type CodexPermission,
  type EngineId,
  type ModelAlias,
  type PermissionMode,
} from "../echoes";

export interface ChatControlBarProps {
  placement: ChatControlPlacement;
  onTogglePlacement?: () => void;
  engine: EngineId;
  busy?: boolean;
  state: ChatState;
  modelValue: ModelAlias;
  modelPending: boolean;
  onModelChange: (alias: ModelAlias) => void;
  permissionMode: PermissionMode;
  onPermissionModeChange: (mode: PermissionMode) => void;
  codexPermissionPending?: boolean;
  onCodexPermissionChange?: (mode: CodexPermission) => void;
  onCodexRefresh?: () => void;
  onCodexSelection?: (model: string, effort: string) => void;
  onCodexMode?: (mode: string) => void;
  agyConfig?: AgyConfigView | null;
  onAgyConfigChange?: (configId: string, value: string) => void;
}

export default function ChatControlBar(props: ChatControlBarProps) {
  const s = () => props.state;
  return (
    <div
      class="chat-head chat-control-bar"
      data-placement={props.placement}
      role="toolbar"
      aria-label="チャット設定"
    >
      <Show when={props.engine === "claude"}>
        <select
          class="echoes-model-select"
          value={props.modelValue}
          onChange={(e) => props.onModelChange(e.currentTarget.value as ModelAlias)}
          title="使用モデル（変更は次のメッセージから適用）"
        >
          <For each={MODEL_OPTIONS}>
            {(opt) => <option value={opt.alias}>{opt.label}</option>}
          </For>
        </select>
        <Show when={props.modelPending}>
          <span class="echoes-model-pending" title="実行中ターンは現行モデルのまま">
            次のメッセージから適用
          </span>
        </Show>
        <select
          class="echoes-permission-select"
          value={props.permissionMode}
          onChange={(e) =>
            props.onPermissionModeChange(e.currentTarget.value as PermissionMode)
          }
          title="承認モード（変更は実行中の会話にすぐ効きます）"
        >
          <For each={PERMISSION_MODE_OPTIONS}>
            {(opt) => (
              <option value={opt.mode} title={opt.hint}>
                {opt.label}
              </option>
            )}
          </For>
        </select>
      </Show>

      <Show when={props.engine === "codex"}>
        <CodexSettingsControls
          config={s().codexConfig}
          busy={
            props.busy ||
            s().streaming ||
            !!s().codexSettingsRequest ||
            (props.codexPermissionPending ?? false)
          }
          connected={s().codexConfig?.runtime != null}
          saving={!!s().codexSettingsRequest}
          error={s().codexSettingsError}
          onSelection={(model, effort) => props.onCodexSelection?.(model, effort)}
          modeAvailable={!!props.onCodexMode}
          runtimeAvailable={false}
          onMode={(mode) => props.onCodexMode?.(mode)}
          permission={
            <CodexPermissions
              state={s().codexPermission}
              pending={props.codexPermissionPending ?? false}
              onChange={(mode) => props.onCodexPermissionChange?.(mode)}
            />
          }
        />
        <Show when={s().codexSettingsError && props.onCodexRefresh}>
          <button
            type="button"
            disabled={!!s().codexSettingsRequest}
            onClick={() => props.onCodexRefresh?.()}
          >
            設定を再取得
          </button>
        </Show>
      </Show>

      <Show when={props.engine === "agy" && props.agyConfig}>
        {(cfg) => (
          <>
            <For each={cfg().options}>
              {(opt) => (
                <label class="echoes-agy-option">
                  <span>{agyOptionLabel(opt.id, opt.name)}</span>
                  <select
                    class="echoes-model-select"
                    aria-label={agyOptionLabel(opt.id, opt.name)}
                    value={opt.current_value}
                    disabled={props.busy || s().streaming}
                    onChange={(e) =>
                      props.onAgyConfigChange?.(opt.id, e.currentTarget.value)
                    }
                  >
                    <For each={opt.choices}>
                      {(choice) => (
                        <option value={choice.value} title={choice.description}>
                          {agyChoiceLabel(opt.id, choice.value, choice.name)}
                        </option>
                      )}
                    </For>
                  </select>
                </label>
              )}
            </For>
            <Show when={cfg().error}>
              <span class="sources-error" role="alert">
                {cfg().error}
              </span>
            </Show>
          </>
        )}
      </Show>

      <Show when={props.onTogglePlacement}>
        <button
          type="button"
          class="chat-control-placement-btn"
          data-action="toggle-control-placement"
          onClick={() => props.onTogglePlacement?.()}
          title={
            props.placement === "composer"
              ? "設定バーを上（ヘッダ側）へ移動"
              : "設定バーを下（入力欄内）へ移動"
          }
          aria-label={
            props.placement === "composer"
              ? "設定バーを上へ移動"
              : "設定バーを下へ移動"
          }
        >
          {props.placement === "composer" ? "↑ 上へ" : "↓ 下へ"}
        </button>
      </Show>
    </div>
  );
}
