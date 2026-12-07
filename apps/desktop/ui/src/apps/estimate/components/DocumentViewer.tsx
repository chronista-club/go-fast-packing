import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import { requestId } from "../../../integrations/agent-chat/ai-settings";
import type { SourceRegionView } from "../estimate";
import type { DocumentRequest } from "../workspace";

export interface DocumentSelection {
  documentId:string; filename:string; original:"adopted"|"current"; page:number; region:SourceRegionView|null;
}
interface Props {
  projectId:string; sessionId:string; revision:number; selection:DocumentSelection;
  onClose:()=>void; onAsk:()=>void;
}
interface PageResult extends DocumentRequest {png:string|null; pages:number|null; error:string|null}
export default function DocumentViewer(props:Props) {
  const [page,setPage]=createSignal(1);
  const [image,setImage]=createSignal<PageResult|null>(null);
  const [pending,setPending]=createSignal<DocumentRequest|null>(null);
  const [error,setError]=createSignal("");
  const [actual,setActual]=createSignal(false);
  let viewer:HTMLElement|undefined;
  let regionElement:HTMLDivElement|undefined;
  let timer:ReturnType<typeof setTimeout>|undefined;
  const request=(next:number)=>{
    if (!Number.isSafeInteger(next) || next<1) return;
    clearTimeout(timer);setPage(next);setImage(null);setError("");
    const identity:DocumentRequest={project_id:props.projectId,session_id:props.sessionId,revision:props.revision,
      document_id:props.selection.documentId,original:props.selection.original,page:next,request_id:requestId()};
    setPending(identity);
    if (!window.ipc) {setPending(null);setError("GFP デスクトップアプリで開いてください。");return;}
    timer=setTimeout(()=>{setPending(null);setError("描画結果を確認できませんでした。再試行してください。");},30000);
    window.ipc.postMessage(JSON.stringify({kind:"pane",cmd:{type:"estimate_document",...identity}}));
  };
  const receive=(event:Event)=>{
    const result=(event as CustomEvent<PageResult>).detail;
    const expected=pending();
    if (!expected || !(Object.keys(expected) as (keyof DocumentRequest)[]).every(key=>expected[key]===result[key])) return;
    clearTimeout(timer);setPending(null);setImage(result);setError(result.error??"");
  };
  window.addEventListener("gfp:estimate-document",receive);
  createEffect(()=>[props.projectId,props.sessionId,props.revision,props.selection] as const,([,,,sel])=>{request(sel.page);viewer?.scrollIntoView({block:"start"});});
  onCleanup(()=>{clearTimeout(timer);setPending(null);window.removeEventListener("gfp:estimate-document",receive);});
  const region=()=>{
    const r=props.selection.region;
    return props.selection.original==="adopted" && page()===props.selection.page && r &&
      [r.x0,r.y0,r.x1,r.y1].every(Number.isFinite) && r.x0>=0 && r.y0>=0 && r.x1<=1 && r.y1<=1 && r.x0<r.x1 && r.y0<r.y1 ? r : null;
  };
  return <section ref={el=>(viewer=el)} class="estimate-document-viewer estimate-workspace-card" aria-label="資料の閲覧">
    <header><h3>{props.selection.filename} · {props.selection.original==="adopted"?"採用PDF":"現在原本（採用内容とは別に閲覧）"}</h3>
      <button onClick={props.onClose}>PDFを閉じる</button></header>
    <div class="estimate-document-controls">
      <button disabled={page()<=1} onClick={()=>request(page()-1)}>前のページ</button>
      <span>{page()}{image()?.pages ? ` / ${image()!.pages}` : ""} ページ</span>
      <button disabled={image()?.pages!=null && page()>=image()!.pages!} onClick={()=>request(page()+1)}>次のページ</button>
      <button onClick={()=>setActual(!actual())}>{actual()?"幅に合わせる":"原寸で見る"}</button>
      <button onClick={props.onAsk}>資料について相談する</button>
    </div>
    <p>読取履歴未記録。表示や出典の記録だけでは、全面確認済みを意味しません。</p>
    <Show when={pending()}><p role="status">PDFを描画中…</p></Show>
    <Show when={error()}><div role="alert"><p>{error()}</p><button onClick={()=>request(page())}>再試行</button></div></Show>
    <Show when={image()?.png}>{png=><div class={["estimate-document-canvas",{actual:actual()}]}><div class="estimate-document-paper">
      <img src={png()} onLoad={()=>regionElement?.scrollIntoView({block:"center",inline:"center"})} alt={`${props.selection.filename} ${page()}ページ`}/>
      <Show when={region()}>{r=><div ref={el=>(regionElement=el)} class="estimate-document-region" aria-label="保存された出典領域" title="保存された出典領域（読取履歴ではありません）"
        style={{left:`${r().x0*100}%`,top:`${r().y0*100}%`,width:`${(r().x1-r().x0)*100}%`,height:`${(r().y1-r().y0)*100}%`}}/>}</Show>
    </div></div>}</Show>
  </section>;
}
