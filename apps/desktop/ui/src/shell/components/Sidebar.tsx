import folderIcon from "@phosphor-icons/core/assets/regular/folder-simple.svg";
import { createSignal, For, Show } from "solid-js";
import {
  engineLabel,
  mcpDotClass,
  planDotClass,
  relativeTime,
  renameIntent,
  type McpRowState,
  type Row,
} from "../../integrations/agent-chat/echoes";

interface SidebarProps {
  onBrowseBox: (folder: {id: string; name: string}) => void;
  rows: Row[];
  activeId: string | null;
  busy: Map<string, boolean>;
  confirmRemoveId: string | null;
  onCreateProject: (name: string) => void;
  onCancelCreate: () => void;
  onSettings: () => void;
  pickedCaseDir: { path: string; suggested_name: string } | null;
  onPickCaseDir: () => void;
  onRelinkCaseDir: (id: string) => void;
  onSwitch: (id: string) => void;
  onRemoveClick: (id: string) => void;
  /** 表示名を変える（案件フォルダの GFP/project.json に書く）。確定判定は renameIntent 済み。 */
  onRename: (id: string, name: string) => void;
  mcp: McpRowState;
  planLive: string | null;
}

export default function Sidebar(props: SidebarProps) {
  const [newName, setNewName] = createSignal("");
  const [editingId, setEditingId] = createSignal<string | null>(null);
  const [draft, setDraft] = createSignal("");

  const startEdit = (id: string, name: string) => {
    setDraft(name);
    setEditingId(id);
  };
  // Enter と blur の両方から呼ばれる。先に編集状態を外して二重送信を防ぐ。
  const commitEdit = (id: string, current: string) => {
    if (editingId() !== id) return;
    setEditingId(null);
    const name = renameIntent(draft(), current);
    if (name != null) props.onRename(id, name);
  };

  // 名前は「入力があればそれ、無ければフォルダ名」。フォルダ名は placeholder として見せる
  // だけで入力欄には流し込まない — 勝手に書き換えると編集中の値を壊すため。
  const effectiveName = () => newName().trim() || props.pickedCaseDir?.suggested_name?.trim() || "";
  const canCreate = () => props.pickedCaseDir != null && effectiveName() !== "";

  const create = () => {
    if (!canCreate()) return;
    props.onCreateProject(effectiveName());
    setNewName("");
  };


  return (
    <aside class="sidebar">
      <div class="sidebar-list">
        <For each={props.rows}>
          {(row) => {
            const isActive = () => row.id === props.activeId;
            const isConfirming = () => props.confirmRemoveId === row.id;
            const isBusy = () => props.busy.get(row.id) === true;
            return (
              <div
                class={["session-row", { active: isActive(), unavailable: !row.available }]}
                onClick={() => props.onSwitch(row.id)}
                title={row.available ? row.name : row.name + "（案件フォルダが見つかりません）"}
              >
                <div class="session-main">
                  <Show
                    when={editingId() === row.id}
                    fallback={
                      <span
                        class="session-title"
                        onDblClick={(e) => {
                          e.stopPropagation();
                          if (row.available) startEdit(row.id, row.name);
                        }}
                      >
                        {row.name}
                      </span>
                    }
                  >
                    <input
                      class="session-rename-input"
                      type="text"
                      value={draft()}
                      ref={(el) => queueMicrotask(() => {
                        el.focus();
                        el.select();
                      })}
                      onClick={(e) => e.stopPropagation()}
                      onInput={(e) => setDraft(e.currentTarget.value)}
                      onKeyDown={(e) => {
                        if (e.isComposing || e.keyCode === 229) return;
                        if (e.key === "Enter") commitEdit(row.id, row.name);
                        if (e.key === "Escape") setEditingId(null);
                      }}
                      onBlur={() => commitEdit(row.id, row.name)}
                    />
                  </Show>
                  <span class="session-meta">
                    {/* claude は既定なのでバッジ無し、codex / agy だけ明示（UI を静かに保つ）。 */}
                    <Show when={row.engine !== "claude"}>
                      <span class="session-engine">{engineLabel(row.engine)}</span>
                    </Show>
                    {/* 案件フォルダが一時的に読めない場合も行は残し、選び直す導線を出す。 */}
                    <Show when={!row.available}>
                      <button
                        class="session-relink"
                        onClick={(e) => {
                          e.stopPropagation();
                          props.onRelinkCaseDir(row.id);
                        }}
                        title="案件フォルダを選び直す"
                      >
                        見つからない
                      </button>
                    </Show>
                    {relativeTime(row.lastActiveMs)}
                    <Show when={isBusy()}>
                      <span class="session-busy">…</span>
                    </Show>
                  </span>
                </div>
                {/* 案件フォルダが読めない行は書き先が無い（native の rename も no-op）ので出さない */}
                <Show when={row.available && editingId() !== row.id}>
                  <button
                    class="session-edit"
                    onClick={(e) => {
                      e.stopPropagation();
                      startEdit(row.id, row.name);
                    }}
                    title="名前を変更"
                  >
                    ✎
                  </button>
                </Show>
                <button
                  class={["session-remove", { confirming: isConfirming() }]}
                  onClick={(e) => {
                    e.stopPropagation();
                    props.onRemoveClick(row.id);
                  }}
                  title={isConfirming() ? "もう一度クリックで削除" : "削除"}
                >
                  {isConfirming() ? "確認" : "×"}
                </button>
              </div>
            );
          }}
        </For>
        <div class="sidebar-create-toolbar">
          <button
            class="sidebar-create-toggle"
            aria-label="案件を追加"
            title="案件フォルダを選ぶ"
            aria-haspopup="dialog"
            onClick={props.onPickCaseDir}
          >
            <span aria-hidden="true">＋</span>
          </button>
        </div>
        {/* 新規案件はアプリ設定の Agent で始める。 */}
        <Show when={props.pickedCaseDir != null}>
        <div class="sidebar-new-form" id="sidebar-create-form">
          {/* 選択済みならフォルダ名を出す。 */}
          <button
            class={["sidebar-pick-case", { picked: props.pickedCaseDir != null }]}
            onClick={props.onPickCaseDir}
            title={props.pickedCaseDir?.path ?? "案件フォルダを選ぶと、その中に GFP フォルダを作ります"}
          >
            {props.pickedCaseDir ? "📁 " + props.pickedCaseDir.suggested_name : "📁 案件フォルダを選ぶ"}
          </button>
          <input
            class="sidebar-new-name"
            type="text"
            placeholder={props.pickedCaseDir?.suggested_name || "プロジェクト名"}
            value={newName()}
            onInput={(e) => setNewName(e.currentTarget.value)}
            onKeyDown={(e) => {
              // IME 変換確定の Enter で誤作成しないよう WKWebView の keyCode 229 も弾く。
              if (e.isComposing || e.keyCode === 229) return;
              if (e.key === "Enter") create();
            }}
          />
          <div class="sidebar-new-buttons">
            <button class="sidebar-new" disabled={!canCreate()} onClick={create}>＋ 案件を作成</button>
            <button class="sidebar-new" onClick={() => { setNewName(""); props.onCancelCreate(); }}>キャンセル</button>
          </div>
        </div>
        </Show>
      </div>
      <div class="sidebar-foot">
      <button class="sidebar-gear" onClick={() => props.onBrowseBox({id:"drive:",name:"Box Drive"})} aria-label="Box Driveを開く" title="Box Driveを開く">
        <span class="phosphor-icon" aria-hidden="true" innerHTML={folderIcon} />
      </button>
      <button class="sidebar-gear" onClick={props.onSettings} aria-label="アプリの設定" title="アプリの設定">
        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
          <circle cx="12" cy="12" r="3" />
          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h0a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h0a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v0a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
        </svg>
      </button>
      <Show when={mcpDotClass(props.mcp) === "ng" || planDotClass(props.mcp.auth, props.planLive) === "ng"}>
        <button class="sidebar-tool-warning" onClick={props.onSettings} aria-label="ツールの状態を確認">!</button>
      </Show>
      </div>
    </aside>
  );
}
