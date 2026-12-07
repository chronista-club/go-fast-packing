import { createSignal, For, onCleanup, onSettled, Show } from "solid-js";

import { requestId } from "../../integrations/agent-chat/ai-settings";

interface Folder { id: string; name: string }
interface Reply { request_id: string; folders?: Folder[]; root?: Folder; error?: string }

/** 案件のローカルパスとは独立した Box のナビゲーション。 */
export default function BoxFolders(props: { onBrowse?: (folder: Folder) => void }) {
  const [folders, setFolders] = createSignal<Folder[]>([]);
  const [root, setRoot] = createSignal<Folder>();
  const [pending, setPending] = createSignal(false);
  const [loaded, setLoaded] = createSignal(false);
  const [error, setError] = createSignal<string>();
  let active: string | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function refresh() {
    if (pending()) return;
    setError(undefined);
    if (!window.ipc) {
      setError("Box の一覧は GFP デスクトップアプリで利用できます。");
      return;
    }
    active = requestId();
    setPending(true);
    timer = setTimeout(() => {
      active = undefined;
      setPending(false);
      setError("Box の応答がありません。再度更新してください。");
    }, 35000);
    window.ipc.postMessage(JSON.stringify({ kind: "box", request_id: active }));
  }

  function receive(event: Event) {
    const reply = (event as CustomEvent<Reply>).detail;
    if (!active || reply?.request_id !== active) return;
    clearTimeout(timer);
    active = undefined;
    setPending(false);
    if (reply.error) { setError(reply.error); return; }
    if (!Array.isArray(reply.folders)) {
      setError("Box の一覧を読み取れませんでした。");
      return;
    }
    setFolders(reply.folders);
    setRoot(reply.root);
    setLoaded(true);
    setError(undefined);
  }

  onSettled(() => {
    window.addEventListener("gfp:box-folders", receive);
    refresh();
  });
  onCleanup(() => {
    clearTimeout(timer);
    window.removeEventListener("gfp:box-folders", receive);
  });

  return <section class="sidebar-box" aria-label="Box 案件フォルダ">
    <div class="sidebar-box-heading">
      <strong>Box Drive</strong><span>案件フォルダ</span>
      <button type="button" disabled={pending()} onClick={refresh} aria-label="Box 案件フォルダ を更新">
        {pending() ? "取得中…" : "更新"}
      </button>
    </div>
    <div class="sidebar-box-meta" title="Box Drive上の案件フォルダを直接参照します。">Box Drive · 資料を探す</div>
    <Show when={root()}>{folder => <a class="sidebar-box-root" href="#box-drive" onClick={event => {
      event.preventDefault();
      props.onBrowse?.(folder());
    }}>📁 {folder().name} ›</a>}</Show>
    <div class="sidebar-box-items" aria-busy={pending() ? "true" : "false"}>
      <For each={folders()}>{folder =>
        <a href="#box-drive" onClick={event => {
          event.preventDefault();
          props.onBrowse?.(folder);
        }}>{folder.name}<span aria-hidden="true">›</span></a>
      }</For>
      <Show when={loaded() && !pending() && !error() && folders().length === 0}>
        <p>このフォルダに案件フォルダはありません。</p>
      </Show>
    </div>
    <Show when={error()}><p class="sidebar-box-error" role="alert">{error()}</p></Show>
  </section>;
}
