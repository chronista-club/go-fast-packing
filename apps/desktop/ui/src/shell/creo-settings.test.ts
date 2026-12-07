import {beforeAll,expect,test} from "bun:test";
import {build} from "esbuild";
import {solidPlugin} from "../../scripts/solid-plugin.mjs";
import {Window} from "happy-dom";
let bundle:string;
beforeAll(async()=>{
  const result=await build({stdin:{contents:`
    import {render} from '@solidjs/web';import {createSignal,createComponent,flush} from 'solid-js';
    import CreoSettings from './components/CreoSettings';
    const [project,setProject]=createSignal('A');
    window.setProject=next=>{setProject(next);flush();};
    window.flush=flush;
    window.dispose=render(()=>createComponent(CreoSettings,{open:true,get projectId(){return project();},get projectName(){return project();}}),document.body);
    flush();
  `,resolveDir:import.meta.dir,loader:"tsx"},bundle:true,write:false,format:"iife",platform:"browser",preserveSymlinks:true,plugins:[solidPlugin()]});
  bundle=result.outputFiles![0].text;
});
test("案件設定の読取失敗は接続状態と分け、アプリの接続解除を妨げない",()=>{
  const win=new Window({settings:{enableJavaScriptEvaluation:true,suppressInsecureJavaScriptEnvironmentWarning:true}});
  const calls:any[]=[];
  Object.assign(win,{ipc:{postMessage:(raw:string)=>calls.push(JSON.parse(raw))}});
  win.eval(bundle);
  try {
    const reply=(extra:any)=>{const request=calls.at(-1);win.dispatchEvent(new win.CustomEvent("gfp:creo",{detail:{request_id:request.request_id,project_id:request.project_id,...extra}}));(win as any).flush();};
    reply({connected:true,atlases:[],selected:null,error:null,case_error:"案件フォルダが見つかりません"});
    expect(win.document.querySelector('[role="status"]')?.textContent).toBe("接続済み");
    expect(win.document.querySelector('[role="alert"]')?.textContent ?? "").toContain("案件フォルダが見つかりません");
    expect(win.document.body.textContent).toContain("AのAtlas: 確認できません");
    expect(win.document.querySelector('select')!.disabled).toBe(true);
    const disconnect=Array.from(win.document.querySelectorAll('button')).find(b=>b.textContent==="このアプリの接続を解除")!;
    expect(disconnect.disabled).toBe(false);
    disconnect.click();(win as any).flush();
    expect(calls.at(-1).action.type).toBe("disconnect");
    reply({connected:false,atlases:[],selected:null,error:null,case_error:"案件フォルダが見つかりません"});
    expect(win.document.querySelector('[role="status"]')?.textContent).toBe("未接続・未確認");
    const check=Array.from(win.document.querySelectorAll('button')).find(b=>b.textContent==="接続を確認")!;
    check.click();(win as any).flush();reply({connected:true,atlases:[],selected:null,error:null,case_error:null});
    expect(win.document.querySelector('[role="alert"]')).toBeNull();
    expect(win.document.querySelector('select')!.disabled).toBe(false);
  } finally {(win as any).dispose();win.happyDOM.abort();}
});
test("Atlas選択は確認済み一覧から行い、案件切替後に届く保存応答を表示しない",()=>{
  const win=new Window({settings:{enableJavaScriptEvaluation:true,suppressInsecureJavaScriptEnvironmentWarning:true}});
  const calls:any[]=[];
  Object.assign(win,{ipc:{postMessage:(raw:string)=>calls.push(JSON.parse(raw))}});
  win.eval(bundle);
  try {
    const reply=(request:any,extra:any)=>{win.dispatchEvent(new win.CustomEvent("gfp:creo",{detail:{request_id:request.request_id,project_id:request.project_id,...extra}}));(win as any).flush();};
    expect(calls).toHaveLength(1);
    expect(calls[0].action.type).toBe("check");
    const atlas={id:"atl_A",name:"Atlas A",path:"/a"};
    reply(calls[0],{connected:true,atlases:[atlas],selected:null});
    let select=win.document.querySelector("select")!;
    expect(select.disabled).toBe(false);
    select.value=atlas.id;select.dispatchEvent(new win.Event("change",{bubbles:true}));(win as any).flush();
    expect(calls).toHaveLength(2);
    expect(calls[1]).toMatchObject({project_id:"A",action:{type:"select",atlas_id:"atl_A"}});
    (win as any).setProject("B");
    expect(calls).toHaveLength(3);
    expect(calls[2].project_id).toBe("B");
    reply(calls[1],{connected:true,atlases:[atlas],selected:atlas});
    expect(win.document.body.textContent).not.toContain("Atlas A");
    const other={id:"atl_B",name:"Atlas B",path:"/b"};
    reply(calls[2],{connected:true,atlases:[other],selected:other});
    expect(win.document.body.textContent).toContain("BのAtlas: Atlas B");
    select=win.document.querySelector("select")!;
    expect(select.value).toBe("atl_B");
    const check=Array.from(win.document.querySelectorAll("button")).find(b=>b.textContent==="接続を確認")!;
    check.click();(win as any).flush();reply(calls[3],{connected:false,selected:other,error:"認証が失効しました"});
    expect(select.disabled).toBe(true);
    expect(win.document.querySelector('[role="alert"]')?.textContent).toContain("認証が失効しました");
    expect(calls.every(c=>["check","select"].includes(c.action.type))).toBe(true);
  } finally {(win as any).dispose();win.happyDOM.abort();}
});
