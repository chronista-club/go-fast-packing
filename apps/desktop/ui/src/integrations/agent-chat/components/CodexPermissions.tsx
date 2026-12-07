import { For, Show, createSignal, createEffect } from "solid-js";
import type { CodexPermission, CodexPermissionState } from "../echoes";

const choices: {mode: CodexPermission; label: string; hint: string; effective: string}[] = [
  {mode:"ask", label:"承認を求める", hint:"読み取りを基本にし、編集やネット利用は承認を求めます。", effective:"on-request / readOnly / user"},
  {mode:"standard", label:"標準", hint:"案件の GFP フォルダ内を編集できます。範囲外の操作は承認を求めます。", effective:"on-request / workspaceWrite / user"},
  {mode:"auto_review", label:"代わりに承認", hint:"標準の作業範囲を使い、承認が必要な操作を自動レビューへ渡します。", effective:"on-request / workspaceWrite / auto_review"},
  {mode:"full_access", label:"フルアクセス", hint:"ファイルとネットワークへのアクセス制限を外します。", effective:"never / dangerFullAccess / user"},
];
export default function CodexPermissions(props: {
  state: CodexPermissionState | null;
  pending: boolean;
  /** Codex が受理した権限設定を出すか。実際の操作結果や接続ツールの権限とは区別する。 */
  showEffective?: boolean;
  onChange: (mode: CodexPermission) => void;
}) {
  const [open,setOpen]=createSignal(false);
  let trigger: HTMLButtonElement | undefined;
  let dialog: HTMLDialogElement | undefined;
  createEffect(() => props.state?.conversation_key, () => { setOpen(false); });
  createEffect(open, (isOpen) => { if (isOpen) dialog?.showModal(); else dialog?.close(); });
  const label=() => choices.find(c=>c.mode===props.state?.selected)?.label ?? "標準";
  const close=() => {setOpen(false);trigger?.focus();};
  return <div class="codex-permissions">
    <button ref={el => (trigger = el)} type="button" disabled={!props.state || props.pending} onClick={()=>setOpen(true)}>{label()}</button>
    <Show when={props.showEffective ?? true}>
      <Show when={props.state?.effective} fallback={<span class="codex-permissions-effective">権限設定：未適用</span>}>
        <details class="codex-permissions-effective"><summary>適用済み設定</summary>{choices.find(c=>c.mode===props.state?.effective)?.effective}</details>
      </Show>
    </Show>
    <Show when={props.state && props.state.selected !== props.state.effective}><span>次の送信から適用</span></Show>
    <Show when={props.pending}><span role="status">保存中…</span></Show>
    <Show when={props.state?.error}><span role="alert">{props.state?.error}</span></Show>
    <dialog ref={el => (dialog = el)} class="codex-permissions-dialog" aria-label="この会話の権限" onCancel={close} onClose={()=>setOpen(false)}>
      <header>この会話の権限<button type="button" aria-label="閉じる" onClick={close}>×</button></header>
      <For each={choices}>{choice=><button type="button" class="codex-permissions-choice" aria-pressed={props.state?.selected===choice.mode ? "true" : "false"}
        disabled={props.pending} onClick={()=>{props.onChange(choice.mode);close();}}>
        <strong>{choice.label}</strong><span>{choice.hint}</span>
      </button>}</For>
      <p>この会話の次の送信から適用します。標準では、Codex の書き込み先を案件の GFP フォルダに限定します。接続ツールの操作は各ツールの権限に従います。この権限設定は個人の Codex 設定には保存しません。</p>
    </dialog>
  </div>;
}
