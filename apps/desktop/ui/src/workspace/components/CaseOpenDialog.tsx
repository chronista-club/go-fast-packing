import { createEffect, Show } from "solid-js";
export interface CaseOpening {requestId?: string; pending: boolean; path?: string; name?: string; fingerprint?: string; legacy?: boolean; message?: string; error?: string}
export default function CaseOpenDialog(props: {state: CaseOpening; onConvert: () => void; onClose: () => void}) {
  let dialog!: HTMLDialogElement;
  createEffect(
    () => Boolean(props.state.pending || props.state.legacy || props.state.error),
    open => {
      if(open && !dialog.open) dialog.showModal();
      if(!open && dialog.open) dialog.close();
    },
  );
  return <dialog ref={dialog} class="case-open-dialog" onCancel={event=>{if(props.state.pending)event.preventDefault();else props.onClose();}} aria-label="案件を開く">
    <h2>{props.state.legacy ? "旧形式の案件を開く" : "案件を開く"}</h2>
    <Show when={props.state.path}><p class="drive-settings-path">{props.state.path}</p></Show>
    <Show when={props.state.pending}><p role="status">{props.state.message ?? "案件を準備中…"}</p></Show>
    <Show when={props.state.legacy && !props.state.pending}>
      <p>案件情報・資料・積算を引き継いで、現在の形式へ変換します。元データはバックアップに残ります。</p>
      <button onClick={props.onConvert}>変換して開く</button>
    </Show>
    <Show when={props.state.error}><p role="alert">{props.state.error}</p></Show>
    <button disabled={props.state.pending} onClick={props.onClose}>{props.state.legacy ? "キャンセル" : "閉じる"}</button>
  </dialog>;
}
