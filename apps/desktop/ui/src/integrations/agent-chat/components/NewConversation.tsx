import { createEffect, createSignal, onCleanup, onSettled, Show } from "solid-js";
import { requestId } from "../ai-settings";

/** 会話だけを刷新する。成功するまで現表示を消さず、nativeのreplay_startで切り替える。 */
export default function NewConversation(props: {
  projectId: string | null;
  conversationKey: string;
  busy: boolean;
  send: (cmd: Record<string, unknown>) => void;
}) {
  let dialog!: HTMLDialogElement;
  const [pending, setPending] = createSignal<string | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [openedKey, setOpenedKey] = createSignal("");
  createEffect(() => props.projectId, () => {
    setPending(null);
    setError(null);
    dialog?.close();
  });
  onSettled(() => {
    const receive = (event: Event) => {
      const reply = (event as CustomEvent<{ project_id: string; request_id: string; error: string | null }>).detail;
      if (reply.project_id !== props.projectId || reply.request_id !== pending()) return;
      setPending(null);
      setError(reply.error);
      if (!reply.error) {
        dialog.close();
        // 新しい会話の権限・モデル設定を既存の attach 経路から取得する。
        props.send({ type: "attach", project_id: props.projectId });
      }
    };
    window.addEventListener("gfp:new-conversation", receive);
    onCleanup(() => window.removeEventListener("gfp:new-conversation", receive));
  });
  const start = () => {
    if (!props.projectId || props.busy || pending()) return;
    const id = requestId();
    setPending(id);
    setError(null);
    props.send({ type: "new_conversation", project_id: props.projectId,
      conversation_key: openedKey(), request_id: id });
  };
  return <>
    <button class="conversation-history-button" disabled={!props.projectId || props.busy || !!pending()}
      title={props.busy ? "処理が終わってから新しい会話を始められます" : "資料と積算を残して、最新ルールで会話を始める"}
      onClick={() => { setError(null); setOpenedKey(props.conversationKey); dialog.showModal(); }}>
      新しい会話
    </button>
    <dialog ref={el => (dialog = el)} class="ai-settings-dialog" aria-labelledby="new-conversation-title"
      onCancel={event => { if (pending()) event.preventDefault(); }}>
      <header><h2 id="new-conversation-title">新しい会話を始める</h2></header>
      <p>資料・積算明細を残し、最新の共通ルールで会話を始めます。</p>
      <p>前の会話は「会話履歴」で読めます。会話内容や会話中のツール許可は引き継ぎません。</p>
      <Show when={props.busy}><p role="status">処理中です。完了してから操作してください。</p></Show>
      <Show when={error()}><p class="sources-error" role="alert">{error()}</p></Show>
      <footer>
        <button disabled={!!pending()} onClick={() => dialog.close()}>キャンセル</button>
        <button disabled={props.busy || !!pending()} onClick={start}>{pending() ? "切り替え中…" : "新しい会話を始める"}</button>
      </footer>
    </dialog>
  </>;
}
