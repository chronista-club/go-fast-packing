import {
  createEffect,
  createSignal,
  For,
  onCleanup,
  onSettled,
  Show,
} from "solid-js";
import {
  DEFAULT_MODEL_ALIAS,
  DEFAULT_PERMISSION_MODE,
  engineLabel,
  type ChatState,
  type EchoesEvent,
  type EngineId,
} from "../echoes";
import { historyState, requestId } from "../ai-settings";
import ChatLog from "./ChatLog";
interface Entry {
  key: string;
  engine: EngineId;
  last_active_ms: number;
}
interface Reply {
  request_id: string;
  project_id: string;
  key: string | null;
  engine?: EngineId;
  entries?: Entry[];
  events?: EchoesEvent[];
  error?: string;
}

export default function ConversationHistory(props: {
  projectId: string | null;
  engine: EngineId;
  send: (cmd: Record<string, unknown>) => void;
}) {
  let dialog!: HTMLDialogElement;
  const [entries, setEntries] = createSignal<Entry[]>([]);
  const [selected, setSelected] = createSignal<string>("");
  const [pending, setPending] = createSignal<string | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [view, setView] = createSignal<{
    engine: EngineId;
    state: ChatState;
  } | null>(null);
  const read = (key: string | null) => {
    if (!props.projectId) return;
    const id = requestId();
    setPending(id);
    setSelected(key ?? "");
    setView(null);
    setError(null);
    props.send({
      type: "conversation_history",
      project_id: props.projectId,
      key,
      request_id: id,
    });
  };
  createEffect(
    () => `${props.projectId}:${props.engine}`,
    () => {
      setEntries([]);
      setView(null);
      setSelected("");
      setPending(null);
      if (dialog?.open) dialog.close();
    },
  );
  onSettled(() => {
    const receive = (event: Event) => {
      const reply = (event as CustomEvent<Reply>).detail;
      if (
        reply.project_id !== props.projectId ||
        reply.request_id !== pending()
      )
        return;
      setPending(null);
      setError(reply.error ?? null);
      if (reply.entries) setEntries(reply.entries);
      if (reply.events && reply.engine)
        setView({ engine: reply.engine, state: historyState(reply.events) });
    };
    window.addEventListener("gfp:conversation-history", receive);
    onCleanup(() =>
      window.removeEventListener("gfp:conversation-history", receive),
    );
  });
  const close = () => {
    setPending(null);
    dialog.close();
  };
  return (
    <>
      <button
        class="conversation-history-button"
        disabled={!props.projectId}
        onClick={() => {
          dialog.showModal();
          read(null);
        }}
      >
        会話履歴
      </button>
      <dialog
        ref={(el) => (dialog = el)}
        class="conversation-history-dialog"
        onCancel={close}
        aria-labelledby="conversation-history-title"
      >
        <header>
          <h2 id="conversation-history-title">会話履歴</h2>
          <button onClick={close}>閉じる</button>
        </header>
        <p>
          以前の会話です。閲覧のみで、現在の会話には内容を引き継ぎません。
        </p>
        <label>
          会話を選ぶ{" "}
          <select
            value={selected()}
            onChange={(e) => read(e.currentTarget.value || null)}
          >
            <option value="">選択してください</option>
            <For each={entries()}>
              {(entry) => (
                <option value={entry.key}>
                  {engineLabel(entry.engine)} ·{" "}
                  {new Date(entry.last_active_ms).toLocaleString("ja-JP")}
                </option>
              )}
            </For>
          </select>
        </label>
        <Show when={pending()}>
          <p role="status">読み込み中…</p>
        </Show>
        <Show when={error()}>
          <p class="sources-error" role="alert">
            {error()}
          </p>
        </Show>
        <Show when={!pending() && !error() && entries().length === 0}>
          <p>過去の会話はまだありません。</p>
        </Show>
        <Show when={view()}>
          {(current) => (
            <div class="history-chat">
              <ChatLog
                readOnly
                state={current().state}
                engine={current().engine}
                logRef={() => {}}
                modelValue={DEFAULT_MODEL_ALIAS}
                modelPending={false}
                permissionMode={DEFAULT_PERMISSION_MODE}
                onModelChange={() => {}}
                onPermissionModeChange={() => {}}
                onPermissionDecide={() => {}}
              />
            </div>
          )}
        </Show>
      </dialog>
    </>
  );
}
