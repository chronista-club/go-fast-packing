import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import { requestId } from "../../integrations/agent-chat/ai-settings";
export default function DriveSettings(props: {open: boolean; onChanged: () => void}) {
  const [state,setState]=createSignal<{path?: string; available?: boolean; error?: string; override?: boolean; pending?: boolean}>({});
  let active: string | undefined;
  let action: string | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const request=(next: "get" | "pick" | "reveal") => {
    if (state().pending) return;
    active=requestId(); action=next;
    setState(s=>({...s,pending:true,error:undefined}));
    if (!window.ipc) {setState(s=>({...s,pending:false,error:"GFP デスクトップアプリで利用できます。"}));return;}
    // フォルダ選択は人の操作を待つ。get/revealだけ応答時間を監視する。
    if (next!=="pick") timer=setTimeout(()=>{active=undefined;setState(s=>({...s,pending:false,error:"応答を確認できませんでした。再確認してください。"}));},15000);
    window.ipc.postMessage(JSON.stringify({kind:"drivesettings",action:next,request_id:active}));
  };
  const receive=(event: Event) => {
    const reply=(event as CustomEvent).detail;
    if (!active || reply?.request_id!==active) return;
    clearTimeout(timer); active=undefined;
    setState(reply);
    if (action==="pick" && reply.saved) props.onChanged();
  };
  window.addEventListener("gfp:drive-settings",receive);
  onCleanup(()=>{clearTimeout(timer);window.removeEventListener("gfp:drive-settings",receive);});
  createEffect(()=>props.open,open=>{if(open) request("get");});
  return <div class="drive-settings">
    <strong>Box Drive</strong>
    <p>案件を探す起点フォルダ</p>
    <p class="drive-settings-path">{state().path ?? "未確認"}</p>
    <Show when={state().available}><p role="status">利用できます</p></Show>
    <Show when={state().override}><p>環境変数で参照先が指定されています。</p></Show>
    <Show when={state().error}><p role="alert">{state().error}</p></Show>
    <div class="drive-settings-actions">
      <button disabled={state().pending || state().override} onClick={()=>request("pick")}>フォルダを選ぶ</button>
      <button disabled={state().pending} onClick={()=>request("get")}>接続を確認</button>
      <button disabled={state().pending || !state().available} onClick={()=>request("reveal")}>Finderで表示</button>
    </div>
    <p class="ai-settings-note">このPCにあるBox Driveを参照します。同期の管理はBox Driveで行います。</p>
  </div>;
}
