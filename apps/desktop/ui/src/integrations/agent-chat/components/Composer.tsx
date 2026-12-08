import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { ImageAttachmentList, MAX_IMAGE_BYTES, type createImageAttachments } from "@chronista-club/agent-chat/images";

interface ComposerProps {
  value: string;
  busy: boolean;
  disabled?: boolean;
  disabledPlaceholder?: string;
  onInput: (text: string) => void;
  onSend: () => void;
  onStop?: () => void;
  stopping?: boolean;
  stopDisabled?: boolean;
  inputRef?: (el: HTMLTextAreaElement) => void;
  images?: ReturnType<typeof createImageAttachments>;
  queue?: { disabled: boolean; onQueue: () => void };
  controls?: JSX.Element;
}

export default function Composer(props: ComposerProps) {
  const [imageError, setImageError] = createSignal<string | null>(null);
  let imagePicker: HTMLInputElement | undefined;
  const onKeyDown = (e: KeyboardEvent) => {
    if (props.disabled) return;
    // IME 変換確定の Enter では送信しない — isComposing（標準）に加え keyCode 229
    // （WebKit が変換中キー入力に付ける値）も見る。これを怠ると日本語入力の変換確定の
    // たびに未確定文が送信される（実機 E2E で「この」「せっしょんのcwd」が暴発した回帰）。
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      props.onSend();
    }
  };

  return (
    <div class="chat-input-wrap">
    <Show when={props.images}>{images => (
      <ImageAttachmentList attachments={images().attachments()} onRemove={images().drop} />
    )}</Show>
    <Show when={imageError()}><p role="alert" class="chat-attachment-error">{imageError()}</p></Show>
    <div class="chat-input">
      <Show when={props.images?.enabled()}>
        <input ref={el => (imagePicker = el)} type="file" accept="image/png,image/jpeg,image/webp,image/gif" multiple hidden
          disabled={props.disabled}
          aria-label="添付する画像を選択" onChange={async e => {
            if (props.disabled) return;
            const files = Array.from(e.currentTarget.files ?? []);
            e.currentTarget.value = "";
            const valid = files.filter(f => ["image/png", "image/jpeg", "image/webp", "image/gif"].includes(f.type) && f.size <= MAX_IMAGE_BYTES);
            setImageError(valid.length !== files.length ? "画像は PNG・JPEG・WebP・GIF、1枚5MBまでです。" : null);
            await props.images?.attach(valid);
          }} />
        <button class="chat-input-attach" aria-label="画像を添付" title="画像を添付（1枚5MBまで）。貼り付け・ドロップにも対応。"
          disabled={props.disabled}
          onClick={() => imagePicker?.click()}>＋</button>
      </Show>
      <textarea
        ref={(el) => props.inputRef?.(el)}
        value={props.value}
        disabled={props.disabled}
        onInput={(e) => props.onInput(e.currentTarget.value)}
        onKeyDown={onKeyDown}
        onPaste={(e) => {
          if (props.disabled) return;
          const files = props.images?.take(e.clipboardData) ?? [];
          if (files.length === 0) return;
          e.preventDefault();
          void props.images?.attach(files);
        }}
        onDragOver={(e) => { if (!props.disabled && props.images?.enabled()) e.preventDefault(); }}
        onDrop={(e) => {
          if (props.disabled) return;
          const files = props.images?.take(e.dataTransfer) ?? [];
          if (files.length === 0) return;
          e.preventDefault();
          void props.images?.attach(files);
        }}
        placeholder={props.disabled ? (props.disabledPlaceholder ?? "左のサイドバーでプロジェクトを選ぶとチャットできます") : "メッセージを入力（Enter で送信 / Shift+Enter で改行）"}
        rows={2}
      />
      <Show when={props.queue}>{queue => (
        <button class="chat-input-queue" onClick={queue().onQueue} disabled={queue().disabled}
          title="応答の後に実行する入力として、送信待ちの列に積みます">次に実行</button>
      )}</Show>
      <Show when={props.onStop}>
        <button class="chat-input-stop" aria-label="応答を停止" onClick={() => props.onStop?.()}
          disabled={props.stopping || props.stopDisabled} title="現在の応答を停止します。会話は続けられます。">
          {props.stopping ? "停止中…" : "■ 停止"}
        </button>
      </Show>
      <button onClick={props.onSend} disabled={props.busy || props.disabled}>
        {!props.disabled && props.busy ? "…" : "送信"}
      </button>
    </div>
    <Show when={props.controls}>{props.controls}</Show>
    </div>
  );
}
