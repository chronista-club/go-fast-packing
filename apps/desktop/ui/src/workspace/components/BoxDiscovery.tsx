import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { requestId } from "../../integrations/agent-chat/ai-settings";
export interface BoxLocation { id: string; name: string }
interface Item extends BoxLocation { type: "folder" | "file" | "web_link"; size?: number; modified_at?: string }
export default function BoxDiscovery(props: { folder: BoxLocation; onClose: () => void; onOpenCase?: (folder: BoxLocation) => void; opening?: {pending: boolean; message?: string; error?: string} }) {
  const [path, setPath] = createSignal<BoxLocation[]>([]);
  const [items, setItems] = createSignal<Item[]>([]);
  const [query, setQuery] = createSignal("");
  const [kind, setKind] = createSignal("all");
  const [selected, setSelected] = createSignal<Item>();
  const [pending, setPending] = createSignal(false);
  const [error, setError] = createSignal<string>();
  let active: string | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let currentPath: BoxLocation[] = [props.folder];
  function load(next: BoxLocation[]) {
    clearTimeout(timer);
    currentPath = next;
    active = requestId();
    setPath(next); setItems([]); setSelected(undefined); setQuery(""); setError(undefined);
    if (!window.ipc) { setError("GFP デスクトップアプリで利用できます。"); return; }
    setPending(true);
    timer = setTimeout(() => { active = undefined; setPending(false); setError("応答がありません。再試行してください。"); }, 35000);
    window.ipc.postMessage(JSON.stringify({kind: "boxbrowse", request_id: active, folder_id: next[next.length - 1].id}));
  }
  function receive(event: Event) {
    const reply = (event as CustomEvent).detail;
    if (!active || reply?.request_id !== active) return;
    clearTimeout(timer); active = undefined; setPending(false);
    if (reply.error) { setError(reply.error); return; }
    if (!Array.isArray(reply.items)) { setError("一覧を読み取れませんでした。"); return; }
    setItems(reply.items);
  }
  window.addEventListener("gfp:box-items", receive);
  onCleanup(() => { clearTimeout(timer); window.removeEventListener("gfp:box-items", receive); });
  createEffect(() => props.folder, folder => load([folder]));
  const caseFolder = () => ["0", "drive:"].includes(props.folder.id) ? path()[1] : props.folder;
  const shown = createMemo(() => items().filter(item => item.name.toLocaleLowerCase().includes(query().trim().toLocaleLowerCase()) &&
    (kind() === "all" || (kind() === "folder" ? item.type === "folder" : item.type === "file" && item.name.toLowerCase().endsWith(".pdf"))))
    .sort((a,b) => Number(b.type === "folder") - Number(a.type === "folder") || a.name.localeCompare(b.name, "ja")));
  return <section class="box-discovery">
    <header><div><h2>Box Drive · 資料を探す</h2><p>設定した案件フォルダと資料を直接参照</p></div><button onClick={props.onClose}>案件画面に戻る</button></header>
    <Show when={props.onOpenCase}>
      <div class="box-case-open">
        <button disabled={!caseFolder() || props.opening?.pending} onClick={() => { const folder = caseFolder(); if (folder) props.onOpenCase?.(folder); }}>
          {props.opening?.pending ? "案件を準備中…" : caseFolder() ? `${caseFolder()!.name} を作業案件として開く` : "案件フォルダを選んでください"}
        </button>
        <p>Box Driveの案件フォルダを直接開きます。積算・履歴は案件フォルダ内の GFP に保存します。</p>
        <p>同期の状態はBox Driveで確認できます。</p>
        <Show when={props.opening?.pending}><p role="status">{props.opening?.message}</p></Show>
        <Show when={props.opening?.error}><p role="alert">{props.opening?.error}</p></Show>
      </div>
    </Show>
    <nav aria-label="Box フォルダの場所"><For each={path()}>{(folder, index) => <><Show when={index() > 0}><span> / </span></Show><button onClick={() => load(currentPath.slice(0, index()+1))}>{folder.name}</button></>}</For></nav>
    <div class="box-discovery-filters"><input aria-label="このフォルダ内の名前で絞り込み" placeholder="このフォルダ内の名前で絞り込み" value={query()} onInput={e => setQuery(e.currentTarget.value)} /><select aria-label="資料の種類" value={kind()} onChange={e => setKind(e.currentTarget.value)}><option value="all">すべて</option><option value="folder">フォルダ</option><option value="pdf">PDF</option></select><button disabled={pending()} onClick={() => load(currentPath)}>更新</button></div>
    <Show when={error()}><p role="alert">{error()} <button onClick={() => load(currentPath)}>再試行</button></p></Show>
    <Show when={pending()}><p role="status">Box Driveを読込中…</p></Show>
    <Show when={!pending() && !error()}>
      <p class="box-discovery-count">{shown().length} / {items().length} 件<Show when={items().length >= 10000}> · 取得上限に達しました</Show></p>
      <div class="box-discovery-list"><For each={shown()} fallback={<p>{items().length ? "条件に一致する資料はありません。" : "このフォルダは空です。"}</p>}>{item =>
        <button class={["box-discovery-item", {selected: selected()?.id === item.id}]} onClick={() => item.type === "folder" ? load([...currentPath, item]) : setSelected(item)}>
          <span>{item.type === "folder" ? "📁" : "📄"} {item.name}</span><small>{item.type === "folder" ? "開く ›" : item.size != null ? `${(item.size/1024).toFixed(0)} KB` : "資料"}</small>
        </button>
      }</For></div>
    </Show>
    <Show when={selected()}>{item => <aside class="box-discovery-detail"><strong>{item().name}</strong><p>{item().id.replace(/^drive:/, "")}</p><Show when={item().modified_at}><p>更新日時: {item().modified_at}</p></Show><p>Box Drive内の資料です。</p><button onClick={() => window.ipc?.postMessage(JSON.stringify({kind:"boxreveal", item_id:item().id}))}>Finder で表示</button></aside>}</Show>
  </section>;
}
