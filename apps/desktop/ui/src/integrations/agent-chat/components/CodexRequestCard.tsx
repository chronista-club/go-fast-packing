import { For, Show, createSignal } from "solid-js";
import { canAllowForSession, type CodexRequest, type CodexResponse } from "../echoes";

export default function CodexRequestCard(props: {
  request: CodexRequest; sending: boolean; error?: string;
  onRespond: (response: CodexResponse) => void;
}) {
  const [answers, setAnswers] = createSignal<Record<string, string>>({});
  const ready = () => props.request.questions.every(q => answers()[q.id]?.trim());
  return <section class="echoes-permission codex-request" aria-label={props.request.title}>
    <h3>{props.request.title}</h3>
    <Show when={props.request.detail !== null}>
      <pre class="echoes-permission-body">{JSON.stringify(props.request.detail, null, 2)}</pre>
    </Show>
    <For each={props.request.questions}>{q => <fieldset disabled={props.sending}>
      <legend>{q.header}: {q.question}</legend>
      <For each={q.options ?? []}>{option => <label class="codex-option">
        <input type="radio" name={`${props.request.request_id}-${q.id}`} checked={answers()[q.id] === option.label}
          onChange={() => setAnswers(old => ({...old, [q.id]: option.label}))} />
        {option.label} — {option.description}
      </label>}</For>
      <label class="codex-answer">回答
        <input type={q.isSecret ? "password" : "text"} autocomplete="off" maxlength={16384}
          value={answers()[q.id] ?? ""} onInput={e => setAnswers(old => ({...old, [q.id]:e.currentTarget.value}))} />
      </label>
    </fieldset>}</For>
    <Show when={props.error}><p role="alert">{props.error}</p></Show>
    <div class="echoes-permission-actions">
      <Show when={props.request.kind === "question"} fallback={<>
        <button class="echoes-permission-btn allow" disabled={props.sending || !props.request.can_accept} onClick={() => props.onRespond({behavior:"allow"})}>今回だけ許可</button>
        <Show when={canAllowForSession(props.request)}>
          <button class="echoes-permission-btn allow" disabled={props.sending} title="この会話の間は同じツールを聞かない" onClick={() => props.onRespond({behavior:"allow_session"})}>この会話では許可</button>
        </Show>
        <button class="echoes-permission-btn deny" disabled={props.sending} onClick={() => props.onRespond({behavior:"deny"})}>拒否</button>
      </>}>
        <button class="echoes-permission-btn allow" disabled={props.sending || !ready()} onClick={() => props.onRespond({behavior:"answer", answers:Object.fromEntries(Object.entries(answers()).map(([id,a]) => [id,[a]]))})}>回答を送信</button>
      </Show>
      <button class="echoes-permission-btn deny" disabled={props.sending} onClick={() => props.onRespond({behavior:"cancel"})}>中断</button>
      <Show when={props.sending}><span role="status">送信中…</span></Show>
    </div>
  </section>;
}
