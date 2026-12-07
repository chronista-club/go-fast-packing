import {createEffect,createSignal,For,onCleanup,Show} from "solid-js";
import {emptyCreo,receiveCreo} from "../../integrations/creo-state";
import {requestId} from "../../integrations/agent-chat/ai-settings";

type Action = {type:"check"|"connect"|"disconnect"|"clear"} | {type:"select";atlas_id:string};
export default function CreoSettings(props:{open:boolean;projectId:string|null;projectName?:string|null}) {
  const [state,setState]=createSignal(emptyCreo(props.projectId??""));
  let timer:ReturnType<typeof setTimeout>|undefined;
  const request=(action:Action, projectId = state().project_id)=>{
    if (state().pending) return;
    const id=requestId();
    setState(s=>({...s,pending:id,error:undefined,connected:false}));
    if (!window.ipc) {setState(s=>({...s,pending:undefined,error:"GFPデスクトップアプリで利用できます。"}));return;}
    // 認証には人の操作を含む。他の操作はnativeの複数HTTP要求に必要な時間を取る。
    timer=setTimeout(()=>setState(s=>s.pending===id ? {...s,pending:undefined,connected:false,atlases:[],error:"応答を確認できませんでした。再確認してください。"}:s),action.type==="connect" ? 390000 : 90000);
    window.ipc.postMessage(JSON.stringify({kind:"creo",request_id:id,project_id:projectId,action}));
  };
  const receive=(event:Event)=>{
    const previous=state(); const next=receiveCreo(previous,(event as CustomEvent).detail);
    if (next===previous) return;
    clearTimeout(timer);setState(next);
  };
  window.addEventListener("gfp:creo",receive);
  onCleanup(()=>{clearTimeout(timer);window.removeEventListener("gfp:creo",receive);});
  createEffect(()=>[props.open,props.projectId] as const,([open,project])=>{
    const projectId=project??"";
    clearTimeout(timer);
    if(!open || !window.ipc){
      setState({...emptyCreo(projectId),...(open&&!window.ipc?{error:"GFPデスクトップアプリで利用できます。"}:{})});
      return;
    }
    const id=requestId();
    setState({...emptyCreo(projectId),pending:id});
    timer=setTimeout(()=>setState(s=>s.pending===id ? {...s,pending:undefined,connected:false,atlases:[],error:"応答を確認できませんでした。再確認してください。"}:s),90000);
    window.ipc.postMessage(JSON.stringify({kind:"creo",request_id:id,project_id:projectId,action:{type:"check"}}));
  });
  return <div class="drive-settings">
    <strong>Creo Memories</strong>
    <p role="status">{state().pending ? "接続を確認しています…" : state().connected ? "接続済み" : "未接続・未確認"}</p>
    <Show when={state().error}><p role="alert">{state().error}</p></Show>
    <div class="drive-settings-actions">
      <button disabled={!!state().pending} onClick={()=>request({type:"connect"})}>接続・再接続</button>
      <button disabled={!!state().pending} onClick={()=>request({type:"check"})}>接続を確認</button>
      <button disabled={!!state().pending} onClick={()=>request({type:"disconnect"})}>このアプリの接続を解除</button>
      <button onClick={()=>window.ipc?.postMessage(JSON.stringify({kind:"open",url:"https://app.creo-memories.in"}))}>Creoを開く</button>
    </div>
    <Show when={state().case_error}><p role="alert">案件のAtlasを確認できません: {state().case_error}</p></Show>
    <Show when={props.projectId} fallback={<p>案件を開くと、記憶を保存するAtlasを選べます。</p>}>
      <p>{props.projectName ?? "この案件"}のAtlas: {state().case_error ? "確認できません" : state().selected?.displayName ?? state().selected?.name ?? "未選択"}</p>
      <label>案件のAtlas
        <select aria-label="案件のAtlas" disabled={!state().connected || !!state().pending || !!state().case_error}
          value={state().selected?.id??""} onChange={e=>{if(e.currentTarget.value) request({type:"select",atlas_id:e.currentTarget.value});}}>
          <option value="" disabled>Atlasを選ぶ</option>
          <Show when={state().selected && !state().atlases.some(a=>a.id===state().selected?.id)}>
            <option value={state().selected!.id} disabled>{state().selected!.displayName??state().selected!.name}（アクセス未確認）</option>
          </Show>
          <For each={state().atlases}>{atlas=><option value={atlas.id}>{atlas.displayName??atlas.name} — {atlas.path}</option>}</For>
        </select>
      </label>
      <button disabled={!!state().pending || !state().selected || !!state().case_error} onClick={()=>request({type:"clear"})}>案件のAtlasを解除</button>
    </Show>
    <p class="ai-settings-note">接続・切替だけで会話や記憶を送信しません。選んだAtlasは次のチャット送信から使用します。</p>
  </div>;
}
