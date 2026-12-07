// 設計記録: 実AppのIPC境界とDOMを通す。実agent/WebViewの確認とは別。
import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../../scripts/solid-plugin.mjs";
import { Window, type HTMLDetailsElement, type HTMLElement, type HTMLInputElement, type HTMLButtonElement, type HTMLSelectElement, type HTMLTextAreaElement } from "happy-dom";

let bundle: string;
let appStyles: string;
const windows: Window[] = [];
beforeAll(async () => {
  appStyles = await Bun.file(new URL("../../index.css",import.meta.url)).text();
  const result = await build({
    stdin: {
      contents: `import { flush } from 'solid-js';
        import '../../main';
        window.__gfpFlush = flush;
        const wrapDispatch = (obj) => {
          if (!obj || typeof obj.dispatchEvent !== 'function' || Object.prototype.hasOwnProperty.call(obj, '__gfpWrapped')) return;
          const orig = obj.dispatchEvent;
          obj.dispatchEvent = function(event) {
            const r = orig.call(this, event);
            try { (this.ownerDocument?.defaultView || this).__gfpFlush?.(); } catch {}
            return r;
          };
          Object.defineProperty(obj, '__gfpWrapped', { value: true });
        };
        const walkProto = (p) => { for (let cur = p; cur && cur !== Object.prototype; cur = Object.getPrototypeOf(cur)) wrapDispatch(cur); };
        wrapDispatch(window);
        walkProto(window);
        for (const tag of ['div', 'button', 'input', 'select', 'textarea']) walkProto(document.createElement(tag));
        for (const tag of ['svg', 'polygon', 'line', 'circle', 'g', 'text']) walkProto(document.createElementNS('http://www.w3.org/2000/svg', tag));
        if (!HTMLElement.prototype.__gfpClickWrapped) {
          const origClick = HTMLElement.prototype.click;
          HTMLElement.prototype.click = function() {
            origClick.call(this);
            try { this.ownerDocument?.defaultView?.__gfpFlush?.(); } catch {}
          };
          Object.defineProperty(HTMLElement.prototype, '__gfpClickWrapped', { value: true });
        }
        const origSetTimeout = window.setTimeout.bind(window);
        window.setTimeout = function(fn, ms, ...args) {
          return origSetTimeout(() => { try { fn(...args); } finally { try { window.__gfpFlush?.(); } catch {} } }, ms);
        };
        flush();`,
      resolveDir: import.meta.dir, loader: "tsx",
    },
    bundle: true, write: false, format: "iife", platform: "browser", preserveSymlinks: true,
    plugins: [solidPlugin()], loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});
afterEach(() => { for (const win of windows.splice(0)) win.happyDOM.abort(); });

function testWindow() {
  const win = new Window({ settings: { enableJavaScriptEvaluation: true, suppressInsecureJavaScriptEnvironmentWarning: true } });
  windows.push(win);
  Object.defineProperty(win, "localStorage", { get() { throw new win.DOMException("opaque origin", "SecurityError"); } });
  win.document.head.innerHTML = `<style>:root { --color-text-primary: #eeeeee; --color-surface-bg-base: #151515; }</style>`;
  win.document.body.innerHTML = '<div id="root"></div>';
  return win;
}

function mount(pane?: Record<string, unknown>, deferPane = false) {
  const win = testWindow();
  const messages: {kind: string; cmd: Record<string, any>; [key: string]: any}[] = [];
  const editorMessages: {kind: string; cmd: Record<string, any>}[] = [];
  let editor: Window | null = null;
  let appearanceView: Record<string, any> | undefined;
  let holdViews = false;
  const queuedViews: Record<string, any>[] = [];
  const emit = (name: string, detail: object) => win.dispatchEvent(new win.CustomEvent(name, {detail}));
  const deliverView = (detail: object) => editor?.dispatchEvent(new editor.CustomEvent("gfp:appearance-view",{detail}));
  const closeEditor = () => {
    if (!editor) return;
    editor.happyDOM.abort();
    editor = null;
    emit("gfp:appearance-window",{open:false});
  };
  // nativeのtransportだけをfixture化し、本体とEditorは別々のDOMで実コードを動かす。
  Object.assign(win,{ipc:{postMessage:(raw:string) => {
    const message = JSON.parse(raw);
    messages.push(message);
    if (message.kind !== "appearance_window") return;
    if (message.cmd.type === "state") {
      appearanceView = message.cmd.state;
      if (holdViews) queuedViews.push(message.cmd.state); else deliverView(message.cmd.state);
    } else if (message.cmd.type === "close") closeEditor();
    else if (message.cmd.type === "open" && !editor) {
      const panel = testWindow();
      editor = panel;
      Object.assign(panel,{__GFP_APPEARANCE_WINDOW__:true,ipc:{postMessage:(raw:string) => {
        const message = JSON.parse(raw);
        editorMessages.push(message);
        if (message.cmd.type === "ready" && appearanceView) deliverView(appearanceView);
        if (message.cmd.type === "action") emit("gfp:appearance-action",message.cmd.action);
        if (message.cmd.type === "close") closeEditor();
      }}});
      panel.eval(bundle);
      emit("gfp:appearance-window",{open:true});
    }
  }}});
  win.eval(bundle);
  const latest = (type: string) => messages.filter(m => m.cmd?.type === type).at(-1)?.cmd;
  emit("gfp:ai-settings", {request_id: latest("get_settings")!.request_id, engine:"claude", installed:{claude:true,codex:true}, error:null});
  const presetList = messages.find(m => m.kind === "appearance" && m.cmd.type === "list")?.cmd;
  if (presetList) emit("gfp:appearance",{request_id:presetList.request_id,presets:{fuji:"oldschool",default:"oldschool"},selected:"fuji",error:null});
  emit("gfp:echoes-sessions", {active_project_id:"case-a", projects:[{id:"case-a",name:"案件A",last_active_ms:1},{id:"case-b",name:"案件B",last_active_ms:0}]});
  if (!deferPane) emit("gfp:pane-state", {project_id:"case-a",pane:pane ?? null});
  const doc = win.document;
  const click = (text: string) => {
    const buttons = [...doc.querySelectorAll<HTMLButtonElement>("button"),...editor?.document.querySelectorAll<HTMLButtonElement>("button") ?? []];
    const button = buttons.find(b => b.textContent === text && b.closest(".estimate-workspace")) ?? buttons.find(b => b.textContent === text);
    expect(button, `button: ${text}`).toBeDefined();
    button!.click();
  };
  const choosePackage = (screen: string) => {
    const el = doc.querySelector<HTMLButtonElement>('button[aria-label="画面を切り替え"]')!;
    expect(el).not.toBeNull();
    el.click();
    const card = doc.querySelector<HTMLButtonElement>(`[role="menuitemradio"][data-screen="${screen}"]`);
    expect(card).not.toBeNull();
    card!.click();
  };
  const select = (id: string) => {
    const el = doc.querySelector<HTMLSelectElement>('select[aria-label="積算案"]')!;
    expect(el).not.toBeNull();
    el.value = id;
    el.dispatchEvent(new win.Event("change", {bubbles:true}));
  };
  const reply = (request: Record<string, any>, id: string | null) => emit("gfp:estimate-workspace", {...request, view:{
    sessions:[{id:"older",project_name:"採用案",revision:3},{id:"newer",project_name:"比較案",revision:8}],
    session: id ? {id, project_name:id === "older" ? "採用案" : "比較案",revision:3,updated_at:"",snapshot_id:null,documents:[],flags:[],items:[{
      id:"item",name:id === "older" ? "土間A" : "土間B",category:"躯体",spec:"",quantity:2.5,unit:"m3",unit_price:0,base_price:null,amount:0,
      note:"厚さは未確定",confidence:"assumed",source:"manual",sources:[],quantity_confidence:null,price_basis:null,
    }]} : null,error:null,
  }});
  return {win,doc,messages,emit,latest,click,select,choosePackage,reply,editorMessages,closeEditor,deliverView,queuedViews,
    holdViews:(hold:boolean) => { holdViews = hold; }, get editor() { return editor; }};
}

test("6STEPを移動してもチャット下書き・実行中表示を保持し、閲覧だけでは送信しない", () => {
  const m = mount();
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "厚さを確認したい";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.emit("gfp:conversation-status", {project_id:"case-a",busy:true});
  m.choosePackage("estimate-v2");
  const labels = ["資料確認","前提整理","方針まとめ","数量拾い","金額算定","見積確認"];
  expect([...m.doc.querySelectorAll('[aria-label="積算のSTEP"] button')].map(b => b.textContent)).toEqual(labels);
  for (const label of labels) m.click(label);
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(composer.value).toBe("厚さを確認したい");
  expect(m.doc.querySelector<HTMLButtonElement>(".chat-input button")!.disabled).toBe(true);
  expect(m.latest("screen_changed")).toMatchObject({screen:"estimate-v2",estimate_step:"review"});
  expect(m.latest("submit")).toBeUndefined();
  expect(m.doc.querySelector('[aria-label="積算のSTEP"]')!.textContent).not.toContain("完了");
});

test("確認事項を案と版を指定して保存し、回答を採用済みと扱わず過去版では編集しない", () => {
  const m = mount();m.choosePackage("estimate-v2");m.reply(m.latest("estimate_read")!,null);m.select("older");
  const records: any[] = [];
  const show = (request: Record<string,any>, revision=3, historical=false) => m.emit("gfp:estimate-workspace", {...request,view:{
    sessions:[{id:"older",project_name:"採用案",revision}],
    session:{id:"older",project_name:"採用案",revision,documents:[],items:[],flags:[],confirmations:records},error:null,
    confirmation_state:{target:{project_id:"p",session_id:"older"},current:{revision,head:null}},
    versions:[{revision:3,updated_at:"",project_name:"採用案"}],historical,
  }});
  show(m.latest("estimate_read")!);
  m.doc.querySelector<HTMLElement>('.estimate-confirmation-editor summary')!.click();
  const fill = (label: string, value: string) => {
    const field=m.doc.querySelector<HTMLTextAreaElement>(`[aria-label="${label}"]`);
    expect(field).not.toBeNull();field!.value=value;field!.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  };
  fill("確認したい内容","土間厚さを確認したい");fill("根拠メモ","図面間で厚さが異なる");
  m.click("確認事項を保存");
  const add=m.latest("confirmation_update")!;
  expect(add.request).toMatchObject({target:{project_id:"p",session_id:"older"},expected:{revision:3,head:null},intent:{kind:"confirmation.add",data:{question:"土間厚さを確認したい"}}});
  expect(m.doc.body.textContent).not.toContain("保存しました。");
  m.emit("gfp:confirmation-saved",{...add,operation_id:add.request.operation_id,project_id:"other",receipt:{target:add.request.target,current:{revision:4,head:null}},error:null});
  expect(m.doc.body.textContent).not.toContain("保存しました。");
  records.push({...add.request.intent.data,answer:null});
  m.emit("gfp:confirmation-saved",{...add,operation_id:add.request.operation_id,receipt:{target:add.request.target,current:{revision:4,head:null},applied:{revision:4,head:null},already_applied:false},error:null});
  show(m.latest("estimate_read")!,4);
  expect(m.doc.body.textContent).toContain("土間厚さを確認したい");
  m.doc.querySelector<HTMLElement>('.estimate-confirmation-list summary')!.click();
  fill("回答原文","120mmで仮置き。設計者へ照会中。");
  const status=m.doc.querySelector<HTMLSelectElement>('[aria-label="回答の状態"]')!;
  status.value="provisional";status.dispatchEvent(new m.win.Event("change",{bubbles:true}));
  m.click("回答を保存");
  const answer=m.latest("confirmation_update")!;
  expect(answer.request).toMatchObject({expected:{revision:4,head:null},intent:{kind:"confirmation.answer",data:{id:records[0].id,answer:{text:"120mmで仮置き。設計者へ照会中。",status:"provisional"}}}});
  records[0].answer=answer.request.intent.data.answer;
  m.emit("gfp:confirmation-saved",{...answer,operation_id:answer.request.operation_id,receipt:{target:answer.request.target,current:{revision:5,head:null},applied:{revision:5,head:null},already_applied:false},error:null});
  show(m.latest("estimate_read")!,5);
  expect(m.doc.body.textContent).toContain("仮回答");
  expect(m.doc.body.textContent).toContain("回答の記録だけでは、条件の採用や数量の確定にはなりません。");
  const select=m.doc.querySelector<HTMLSelectElement>('[aria-label="表示する版"]')!;
  select.value="3";select.dispatchEvent(new m.win.Event("change",{bubbles:true}));show(m.latest("estimate_read")!,3,true);
  expect(m.doc.querySelector('[aria-label="確認したい内容"]')).toBeNull();
  expect(m.doc.querySelector('[aria-label="回答原文"]')).toBeNull();
});

test("確認事項の下書きと保存結果は案ごとに保持し、再読込後も再送要求を変えない", () => {
  const m=mount();m.choosePackage("estimate-v2");m.reply(m.latest("estimate_read")!,null);m.select("older");
  const show=(id:string,revision:number,records:any[]=[])=>m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view:{
    sessions:[{id:"older",project_name:"採用案",revision},{id:"newer",project_name:"比較案",revision:3}],
    session:{id,project_name:id,revision,documents:[],items:[],flags:[],confirmations:records},error:null,
    confirmation_state:{target:{project_id:"p",session_id:id},current:{revision,head:null}},
  }});
  const fill=(label:string,value:string)=>{const field=m.doc.querySelector<HTMLTextAreaElement>(`[aria-label="${label}"]`)!;expect(field).not.toBeNull();field.value=value;field.dispatchEvent(new m.win.Event("input",{bubbles:true}));};
  const result=(attempt:any,error:string|null)=>m.emit("gfp:confirmation-saved",{...attempt,operation_id:attempt.request.operation_id,error,
    receipt:error ? null : {target:attempt.request.target,applied:{revision:4,head:null},current:{revision:4,head:null},already_applied:false}});
  show("older",3);fill("確認したい内容","A案の確認");m.click("確認事項を保存");const a=m.latest("confirmation_update")!;
  m.select("newer");show("newer",3);fill("確認したい内容","B案の下書き");
  const pendingRead=m.latest("estimate_read");result(a,null);
  expect(m.latest("estimate_read")).toBe(pendingRead);
  expect(m.doc.querySelector<HTMLTextAreaElement>('[aria-label="確認したい内容"]')!.value).toBe("B案の下書き");
  m.select("older");show("older",4,[{...a.request.intent.data,answer:null}]);
  expect(m.doc.querySelector<HTMLTextAreaElement>('[aria-label="確認したい内容"]')!.value).toBe("");
  fill("回答原文","設計者へ確認中");m.click("回答を保存");const answer=m.latest("confirmation_update")!;
  result(answer,"版が変わっています");
  expect(m.doc.querySelector<HTMLTextAreaElement>('[aria-label="回答原文"]')!.value).toBe("設計者へ確認中");
  m.click("現在版を読み直す");show("older",6,[{...a.request.intent.data,answer:null}]);
  m.click("同じ操作で保存結果を照合");const retry=m.latest("confirmation_update")!;
  expect(retry.request).toEqual(answer.request);
  expect(retry.request_id).not.toBe(answer.request_id);
  expect(retry.request.expected.revision).toBe(4);
  m.select("newer");show("newer",3);
  expect(m.doc.querySelector<HTMLTextAreaElement>('[aria-label="確認したい内容"]')!.value).toBe("B案の下書き");
});

test("選択を変えた後の古い案・別案件・同じ案の古い要求は表示を上書きしない", () => {
  const m = mount(); m.choosePackage("estimate-v2");
  m.reply(m.latest("estimate_read")!, null);
  m.select("older"); const older = m.latest("estimate_read")!;
  m.select("newer"); const newer = m.latest("estimate_read")!;
  m.reply(newer,"newer"); m.reply(older,"older");
  expect(m.doc.querySelector<HTMLSelectElement>('select[aria-label="積算案"]')!.value).toBe("newer");
  m.click("数量拾い");
  expect(m.doc.querySelector(".estimate-workspace")!.textContent).toContain("土間B");
  expect(m.doc.querySelector(".estimate-workspace")!.textContent).not.toContain("土間A");
  m.reply({...newer,project_id:"case-b"},"older");
  m.click("再読込"); const refresh = m.latest("estimate_read")!;
  expect(refresh.session_id).toBe("newer");
  m.reply(newer,"older");
  expect(m.doc.querySelector(".estimate-workspace")!.textContent).not.toContain("土間A");
  m.reply(refresh,"newer");
  expect(m.doc.querySelector(".estimate-workspace")!.textContent).toContain("単価根拠欄は未記録");
  m.emit("gfp:estimate", {project_id:"case-a",view:{session:{id:"older"}}});
  expect(m.latest("estimate_read")!.session_id).toBe("newer");
});

test("保存したSTEPと案を復元し、遅い復元値や旧工程通知で戻さず、送信に対象を添える", () => {
  const m = mount({last_screen:"estimate-v2",estimate_step:"quantities",estimate_session_id:"older",companion_open:true,companion_side:"right"});
  expect(m.latest("estimate_read")).toMatchObject({project_id:"case-a",session_id:"older"});
  m.reply(m.latest("estimate_read")!,"older");
  expect(m.doc.querySelector<HTMLSelectElement>('select[aria-label="積算案"]')!.value).toBe("older");
  m.click("金額算定");
  m.emit("gfp:pane-state", {project_id:"case-a",pane:{last_screen:"estimate",companion_open:false}});
  m.emit("gfp:phases", {project_id:"case-a",facts:{sources:null,sessions:[],deliveries:[]}});
  expect(m.doc.querySelector('[aria-label="積算のSTEP"] [aria-current="step"]')!.textContent).toBe("金額算定");
  const input = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  input.value="単価根拠を教えて"; input.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  m.click("送信");
  expect(m.latest("submit")!.text).toContain("older");
  expect(m.latest("submit")!.text).toContain("金額算定");
  expect(m.latest("submit")!.text).toContain("単価根拠を教えて");
  expect(m.doc.querySelector(".companion-chat")!.textContent).toContain("積算案ID: older");
  expect(m.latest("screen_changed")).toMatchObject({estimate_session_id:"older",estimate_step:"pricing"});
});

const savedPane = {last_screen:"project",estimate_session_id:"older",estimate_step:"pricing",companion_open:true,companion_side:"left"};

// 設計記録: 外観を調整しても業務画面と入力中の会話を維持する。
test("設定からCreo Editorを開閉してもSTEPとチャット入力を保持する", () => {
  const m = mount({...savedPane,last_screen:"estimate-v2"});
  m.reply(m.latest("estimate_read")!,"older");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "色の確認中も残す下書き";
  composer.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  m.doc.querySelector<HTMLButtonElement>('[aria-label="アプリの設定"]')!.click();
  m.click("GFPエディタを開く");
  expect(m.doc.querySelector('dialog[open]')).toBeNull();
  expect(m.doc.querySelector('[aria-label="外観の保存"]')).toBeNull();
  expect(m.editor?.document.title).toBe("GFPエディタ");
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(composer.value).toBe("色の確認中も残す下書き");
  m.editor!.document.dispatchEvent(new m.editor!.KeyboardEvent("keydown",{key:"Escape",bubbles:true}));
  expect(m.editor).toBeNull();
  expect(m.doc.querySelector('[aria-label="外観の保存"]')).toBeNull();
  expect(m.doc.querySelector('[aria-current="step"]')!.textContent).toBe("金額算定");
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(m.latest("submit")).toBeUndefined();
});

// 設計記録: 操作案を実データと既存Composerへつなぐ。
test("前後のSTEP移動は閲覧だけを変え、端で止まり、次へ渡す内容を示す", () => {
  const m = mount({...savedPane,last_screen:"estimate-v2",estimate_step:"documents"});
  m.reply(m.latest("estimate_read")!,"older");
  const requests = m.messages.filter(message => message.cmd?.type === "estimate_read").length;
  const previous = () => [...m.doc.querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "前のSTEP")!;
  expect(previous()).toBeDefined();
  expect(previous().disabled).toBe(true);
  m.click("次のSTEPを見る");
  expect(m.doc.querySelector('[aria-current="step"]')!.textContent).toBe("前提整理");
  expect(m.doc.querySelector('[aria-label="次へ渡すもの"]')!.textContent).toContain("対象範囲");
  m.click("前のSTEP");
  expect(previous().disabled).toBe(true);
  m.click("見積確認");
  expect([...m.doc.querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "次のSTEPを見る")!.disabled).toBe(true);
  expect(m.messages.filter(message => message.cmd?.type === "estimate_read")).toHaveLength(requests);
  expect(m.latest("submit")).toBeUndefined();
});

test("明細メモと確認ポイントから相談文を作り、案を変えても相談元を保持して送る", () => {
  const m = mount({...savedPane,last_screen:"estimate-v2",estimate_step:"assumptions"});
  m.reply(m.latest("estimate_read")!,"older");
  expect(m.doc.querySelector('[aria-label="前提メモ"]')?.textContent).toContain("厚さは未確定");
  expect(m.doc.querySelector('[aria-label="確認ポイント"]')?.textContent).toContain("出典欄未記録 1行");
  m.click("このメモを相談する");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("積算案ID: older");
  expect(composer.value).toContain("土間A");
  expect(composer.value).toContain("厚さは未確定");
  expect(composer.value).toContain("保存版: 3");
  expect(m.latest("submit")).toBeUndefined();
  m.select("newer");m.reply(m.latest("estimate_read")!,"newer");m.click("金額算定");
  m.click("送信");
  expect(m.latest("submit")!.text).toContain("積算案ID: older");
  expect(m.latest("submit")!.text).not.toContain("積算案ID: newer");
  expect(m.latest("submit")!.text.match(/\[積算v2の閲覧対象\]/g)).toHaveLength(1);
});

test("確認ポイントの相談は入力中の文章を置換せず、その理由を知らせる", () => {
  const m = mount({...savedPane,last_screen:"estimate-v2",estimate_step:"assumptions"});
  m.reply(m.latest("estimate_read")!,"older");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "既存の相談文";composer.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  m.click("確認ポイントを相談する");
  expect(composer.value).toBe("既存の相談文");
  expect(m.doc.querySelector('[role="status"].estimate-ask-status')?.textContent).toContain("入力中の文章を残しています");
  expect(m.latest("submit")).toBeUndefined();
});

test("復元前の画面移動は保存を待ち、未操作の案・STEPと統合して次回も復元する", () => {
  const m = mount(undefined,true);
  m.choosePackage("estimate-v2");
  expect(m.latest("screen_changed")).toBeUndefined();
  m.emit("gfp:pane-state",{project_id:"case-a",pane:savedPane});
  expect(m.latest("estimate_read")).toMatchObject({project_id:"case-a",session_id:"older"});
  expect(m.doc.querySelector('[aria-current="step"]')!.textContent).toBe("金額算定");
  const save = m.latest("screen_changed")!;
  expect(save).toMatchObject({screen:"estimate-v2",estimate_session_id:"older",estimate_step:"pricing",companion_side:"left"});
  expect(m.messages.filter(message => message.cmd?.type === "screen_changed")).toHaveLength(1);
  const reopened = mount({...save,last_screen:save.screen});
  expect(reopened.latest("estimate_read")).toMatchObject({session_id:"older"});
  expect(reopened.doc.querySelector('[aria-current="step"]')!.textContent).toBe("金額算定");
});

test("復元前に明示した未選択・STEP・チャット開閉は復元値より優先する", () => {
  const m = mount(undefined,true);
  m.choosePackage("estimate-v2");m.reply(m.latest("estimate_read")!,null);
  m.select("newer");m.select("");m.click("数量拾い");
  m.doc.querySelector<HTMLButtonElement>(".companion-toggle")!.click();
  expect(m.latest("screen_changed")).toBeUndefined();
  m.emit("gfp:pane-state",{project_id:"case-a",pane:savedPane});
  expect(m.latest("screen_changed")).toMatchObject({screen:"estimate-v2",estimate_session_id:null,estimate_step:"quantities",companion_open:false,companion_side:"left"});
  expect(m.doc.querySelector('[aria-current="step"]')!.textContent).toBe("数量拾い");
});

test("復元前のチャット開閉だけでは保存済みの画面・案・STEPを失わない", () => {
  const m = mount(undefined,true);
  m.doc.querySelector<HTMLButtonElement>(".companion-toggle")!.click();
  expect(m.latest("screen_changed")).toBeUndefined();
  m.emit("gfp:pane-state",{project_id:"case-a",pane:{...savedPane,last_screen:"estimate-v2"}});
  expect(m.latest("estimate_read")).toMatchObject({session_id:"older"});
  expect(m.latest("screen_changed")).toMatchObject({screen:"estimate-v2",estimate_session_id:"older",estimate_step:"pricing",companion_open:false});
});

test("復元待ちで案件を離れても、遅い復元や保留中の保存を次の案件へ混ぜない", () => {
  const m = mount(undefined,true);m.choosePackage("estimate-v2");
  m.emit("gfp:echoes-sessions",{active_project_id:"case-b",projects:[{id:"case-a",name:"案件A",last_active_ms:1},{id:"case-b",name:"案件B",last_active_ms:2}]});
  m.emit("gfp:pane-state",{project_id:"case-a",pane:savedPane});
  m.emit("gfp:pane-state",{project_id:"case-b",pane:{...savedPane,last_screen:"estimate-v2",estimate_session_id:"newer"}});
  expect(m.latest("estimate_read")).toMatchObject({project_id:"case-b",session_id:"newer"});
  expect(m.latest("screen_changed")).toBeUndefined();
});

function openAppearance(m: ReturnType<typeof mount>) {
  m.doc.querySelector<HTMLButtonElement>('[aria-label="アプリの設定"]')!.click();
  m.click("GFPエディタを開く");
}
function appearanceReply(m: ReturnType<typeof mount>, request: Record<string, any>, values: object, error: string | null = null) {
  m.emit("gfp:appearance", {request_id:request.request_id, theme:request.theme, preset:request.preset, values, error});
}
// 保存済みの外観を保持する本体controllerの検証。
let appearanceSeq = 0;
function appearanceAction(m: ReturnType<typeof mount>, intent: Record<string, unknown>) {
  const current = m.latest("state")!.state;
  appearanceSeq = Math.max(appearanceSeq,current.ack?.seq ?? 0) + 1;
  const action = {...intent,client_id:"controller-test",seq:appearanceSeq,theme:current.theme,epoch:current.epoch};
  m.editorMessages.push({kind:"appearance_window",cmd:{type:"action",action}});
  m.emit("gfp:appearance-action",action);
}
function changeTextColor(m: ReturnType<typeof mount>, value: string) {
  appearanceAction(m,{intent:"set",field:"color.text.primary",value});
}
function appearanceState(m: ReturnType<typeof mount>) { return m.latest("state")!.state.state; }

// 設計記録: Editorは業務画面に重ねずnativeの別窓を要求する。
test("Editorを別窓で開く要求を送り、本体のSTEPとチャットを維持する", () => {
  const m = mount({...savedPane,last_screen:"estimate-v2"});
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "別窓の確認中も残す";
  composer.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  openAppearance(m);
  expect(m.messages.some(message => message.kind === "appearance_window" && message.cmd.type === "open")).toBe(true);
  expect(m.doc.querySelector('[aria-label="外観の保存"]')).toBeNull();
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(composer.value).toBe("別窓の確認中も残す");
  expect(m.doc.querySelector('[aria-current="step"]')!.textContent).toBe("金額算定");
});

test("Editorのショートカット開閉とEscapeで、テーマ表示と外観の下書きを保持する", () => {
  const m = mount();
  appearanceReply(m,m.latest("get")!,{});
  const toggle = () => m.doc.dispatchEvent(new m.win.KeyboardEvent("keydown",{key:"e",ctrlKey:true,shiftKey:true,bubbles:true}));
  toggle();
  expect(m.editor?.document.title).toBe("GFPエディタ");
  expect(m.editor?.document.querySelector(".chat-input")).toBeNull();
  changeTextColor(m,"#eeddcc");
  m.editor!.document.dispatchEvent(new m.editor!.KeyboardEvent("keydown",{key:"Escape",bubbles:true}));
  expect(m.editor).toBeNull();
  toggle();
  expect(appearanceState(m).draft).not.toEqual(appearanceState(m).saved);
  toggle();
  expect(m.doc.querySelector('[aria-label="外観の保存"]')).toBeNull();
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#eeddcc");
  expect(m.latest("save")).toBeUndefined();
});

test("外観は即時反映し、保存中の追加編集を保存応答で巻き戻さない", () => {
  const m = mount();
  openAppearance(m);
  appearanceReply(m,m.latest("get")!,{});
  changeTextColor(m,"#eeddcc");
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#eeddcc");
  appearanceAction(m,{intent:"save"});
  const saving = m.latest("save")!;
  expect(saving.values["color.text.primary"]).toBe("#eeddcc");
  changeTextColor(m,"#ccddee");
  appearanceReply(m,saving,saving.values);
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#ccddee");
  expect(appearanceState(m).draft).not.toEqual(appearanceState(m).saved);
  appearanceAction(m,{intent:"restore"});
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#eeddcc");
});

test("外観のテーマ別下書きと遅延応答を分離し、ChatのDOMを保持する", () => {
  const m = mount();
  const composer = m.doc.querySelector(".chat-input textarea");
  openAppearance(m);
  const oldRequest = m.latest("get")!;
  appearanceReply(m,oldRequest,{});
  changeTextColor(m,"#eeddcc");
  m.editor!.document.dispatchEvent(new m.editor!.KeyboardEvent("keydown",{key:"Escape",bubbles:true}));
  m.doc.querySelector<HTMLButtonElement>('[aria-label="アプリの設定"]')!.click();
  m.doc.querySelector<HTMLInputElement>('input[name="theme"][value="mint"]')!.click();
  const mintRequest = m.latest("get")!;
  expect(mintRequest.theme).toBe("mint");
  appearanceReply(m,oldRequest,{"color.text.primary":"#ff0000"});
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).not.toBe("#ff0000");
  appearanceReply(m,mintRequest,{"color.text.primary":"#aabbcc"});
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#aabbcc");
  m.doc.querySelector<HTMLInputElement>('input[name="theme"][value="oldschool"]')!.click();
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#eeddcc");
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
});

test("外観の保存失敗は下書きと直前の保存値を残して表示する", () => {
  const m = mount();
  openAppearance(m);
  appearanceReply(m,m.latest("get")!,{"color.text.primary":"#aabbcc"});
  changeTextColor(m,"#eeddcc");
  appearanceAction(m,{intent:"save"});
  appearanceReply(m,m.latest("save")!,{},"保存先に書き込めません");
  expect(appearanceState(m).error).toBe("保存先に書き込めません");
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#eeddcc");
  appearanceAction(m,{intent:"restore"});
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#aabbcc");
});

test("外観の読取失敗中は保存できず、再読込で保存値を復元する", () => {
  const m = mount();
  openAppearance(m);
  appearanceReply(m,m.latest("get")!,{},"外観を読めません");
  appearanceAction(m,{intent:"save"});
  expect(m.latest("save")).toBeUndefined();
  appearanceAction(m,{intent:"reload"});
  appearanceReply(m,m.latest("get")!,{"color.text.primary":"#aabbcc"});
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#aabbcc");
});

test("別窓は本体の外観に追従し、後着した古い表示で巻き戻らない", () => {
  const m = mount();
  openAppearance(m);
  appearanceReply(m,m.latest("get")!,{});
  m.holdViews(true);
  changeTextColor(m,"#aabbcc");
  changeTextColor(m,"#ccddee");
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#ccddee");
  expect(m.queuedViews.length).toBeGreaterThanOrEqual(2);
  m.deliverView(m.queuedViews[0]);
  expect(m.editor!.document.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#aabbcc");
  m.deliverView(m.queuedViews.at(-1)!);
  m.deliverView(m.queuedViews[0]);
  expect(m.editor!.document.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#ccddee");
  m.holdViews(false);
  appearanceAction(m,{intent:"save"});
  expect(m.latest("save")!.values["color.text.primary"]).toBe("#ccddee");
});

test("開いたEditorもテーマに追従し、同じテーマへ戻った後の古い操作を拒否する", () => {
  const m = mount();
  openAppearance(m);
  appearanceReply(m,m.latest("get")!,{});
  const panel = m.editor;
  changeTextColor(m,"#aabbcc");
  const old = m.editorMessages.find(message => message.cmd.type === "action")!.cmd.action;
  m.doc.querySelector<HTMLButtonElement>('[aria-label="アプリの設定"]')!.click();
  m.doc.querySelector<HTMLInputElement>('input[name="theme"][value="mint"]')!.click();
  appearanceReply(m,m.latest("get")!,{"color.text.primary":"#ccddee"});
  expect(m.editor).toBe(panel);
  expect(panel!.document.querySelector<HTMLInputElement>('input[name="editor-theme"][value="mint"]')!.checked).toBe(true);
  expect(panel!.document.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#ccddee");
  m.doc.querySelector<HTMLInputElement>('input[name="theme"][value="oldschool"]')!.click();
  m.emit("gfp:appearance-action",{...old,seq:old.seq+100,value:"#ff0000"});
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#aabbcc");
  expect(panel!.document.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#aabbcc");
  m.closeEditor();
  openAppearance(m);
  changeTextColor(m,"#eeddcc");
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#eeddcc");
});

test("別窓の作成失敗を本体で知らせ、チャットを保持する", () => {
  const m = mount();
  const composer = m.doc.querySelector(".chat-input textarea");
  openAppearance(m);
  m.emit("gfp:appearance-window",{open:false,error:"ウィンドウを開けませんでした"});
  expect(m.doc.querySelector('[role="alert"]')!.textContent).toContain("ウィンドウを開けませんでした");
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(m.editor).toBeNull();
});

// 設計記録: Editor内のテーマ選択を、本体の保存経路につなぐ。
function selectEditorTheme(m: ReturnType<typeof mount>, id: string) {
  const choice = m.editor!.document.querySelector<HTMLInputElement>(`input[name="editor-theme"][value="${id}"]`);
  expect(choice, `Editor theme: ${id}`).not.toBeNull();
  choice!.click();
}
function themeReply(m: ReturnType<typeof mount>, request: Record<string, any>, error: string | null = null) {
  m.emit("gfp:ai-settings", {request_id:request.request_id,engine:"claude",installed:{claude:true,codex:true},theme:request.theme,error});
}

test("GFPエディタは重複ヘッダを置かず、パンくずと折りたためるアプリ全体パネルを使う", () => {
  const m = mount(); openAppearance(m);
  const panel = m.editor!.document;
  expect(panel.title).toBe("GFPエディタ");
  expect(panel.querySelector('header') === null).toBe(true);
  expect(panel.querySelector('[aria-label="GFPエディタを閉じる"]') === null).toBe(true);
  expect(panel.querySelector('nav[aria-label="パンくず"] [aria-current="page"]')?.textContent).toBe("外観");
  const group = panel.querySelector('details[aria-labelledby="appearance-global-title"]')!;
  expect(group).not.toBeNull();
  expect(group.hasAttribute("open")).toBe(true);
  const summary = group.querySelector('summary')!;
  summary.click();
  expect(group.hasAttribute("open")).toBe(false);
  summary.click();
  expect(group.hasAttribute("open")).toBe(true);
  expect([...group.querySelectorAll('input[name="editor-theme"]')].map(el => el.getAttribute('value'))).toEqual(["oldschool","mint","sora","contrast"]);
  expect(panel.querySelector('.appearance-details')).toBeNull();
  expect(panel.querySelector('[aria-label="外観の保存"]')).toBeNull();
  expect(panel.querySelector('input[type="color"], input[type="range"]')).toBeNull();
});

function backgroundInput(m: ReturnType<typeof mount>, value: string, label = "背景色の値") {
  const input = m.editor!.document.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`);
  expect(input, label).not.toBeNull();
  input!.value = value;
  input!.dispatchEvent(new m.editor!.Event("input",{bubbles:true}));
}

test("背景色のOKLCHピッカーとHEX欄が同期し、開くだけでは保存色を変えない", () => {
  const m = mount(); openAppearance(m); appearanceReply(m,m.latest("get")!,{"color.surface.bg.base":"#ff0000"});
  const panel = m.editor!.document;
  expect(panel.querySelector('input[type="color"]')).toBeNull();
  panel.querySelector<HTMLButtonElement>('button[aria-label="背景色を選ぶ"]')!.click();
  expect(appearanceState(m).draft["color.surface.bg.base"]).toBe("#ff0000");
  const lightness = panel.querySelector<HTMLInputElement>('input[type="range"][aria-label="背景色の明るさ (L)"]')!;
  expect(Number(lightness.value)).toBeCloseTo(62.796,2);
  lightness.value = "70"; lightness.dispatchEvent(new m.editor!.Event("input",{bubbles:true}));
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toStartWith("oklch(0.7 ");
  expect(panel.querySelector<HTMLInputElement>('input[aria-label="背景色の値"]')!.value).toMatch(/^#[0-9a-f]{6}$/);
  m.click("外観を保存");
  expect(m.latest("save")!.values["color.surface.bg.base"]).toStartWith("oklch(0.7 ");
});

test("HEXは6桁が揃ってから反映し、入力途中は色と保存済み値を保つ", () => {
  const m = mount(); openAppearance(m); appearanceReply(m,m.latest("get")!,{"color.surface.bg.base":"#283848"});
  backgroundInput(m,"#abc","背景色の値");
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("#283848");
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="背景色の値"]')!.value).toBe("#abc");
  expect([...m.editor!.document.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === "外観を保存")!.disabled).toBe(true);
  m.click("保存した背景に戻す");
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="背景色の値"]')!.value).toBe("#283848");
  expect(m.editor!.document.querySelector('[role="alert"]')).toBeNull();
  backgroundInput(m,"#A1b2C3","背景色の値");
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("#a1b2c3");
  m.click("外観を保存");
  expect(m.latest("save")!.values["color.surface.bg.base"]).toBe("#a1b2c3");
});

test("広色域と透明度を含む既存OKLCHを開いただけでHEXへ変換せず、調整時も透明度を保つ", () => {
  const m = mount(); openAppearance(m);
  const original = "oklch(0.75 0.3 150 / 0.5)";
  appearanceReply(m,m.latest("get")!,{"color.header.background":original});
  const panel = m.editor!.document;
  panel.querySelector<HTMLButtonElement>('button[aria-label="ヘッダの背景色を選ぶ"]')?.click();
  expect(panel.querySelector('[data-color-approximation]')?.textContent).toContain("sRGB");
  expect(appearanceState(m).draft["color.header.background"]).toBe(original);
  backgroundInput(m,"#283848"); m.click("外観を保存");
  const saving = m.latest("save")!;
  expect(saving.values["color.header.background"]).toBe(original);
  appearanceReply(m,saving,saving.values);
  const hue = panel.querySelector<HTMLInputElement>('input[type="range"][aria-label="ヘッダの背景色の色相 (H)"]')!;
  hue.value = "160"; hue.dispatchEvent(new m.editor!.Event("input",{bubbles:true}));
  expect(m.doc.documentElement.style.getPropertyValue("--gfp-header-background")).toBe("oklch(0.75 0.3 160 / 0.5)");
});

test("背景色を即時反映・保存し、保存中の編集とテーマごとの背景を保持する", () => {
  const m = mount({...savedPane,last_screen:"estimate-v2"}); openAppearance(m);
  const composer = m.doc.querySelector('.chat-input textarea');
  appearanceReply(m,m.latest("get")!,{"color.text.primary":"#aabbcc"});
  backgroundInput(m,"#283848");
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("#283848");
  expect(m.editor!.document.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("#283848");
  m.click("外観を保存");
  const saving = m.latest("save")!;
  expect(saving.values).toMatchObject({"color.surface.bg.base":"#283848","color.text.primary":"#aabbcc"});
  expect(m.editor!.document.querySelector('[data-appearance-status]')?.textContent).toContain("保存中");
  backgroundInput(m,"#384858");
  appearanceReply(m,saving,saving.values);
  expect(m.editor!.document.querySelector('[data-appearance-status]')?.textContent).toContain("未保存");
  m.click("保存した背景に戻す");
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("#283848");
  selectEditorTheme(m,"mint");
  appearanceReply(m,m.latest("get")!,{"color.surface.bg.base":"#203028"});
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="背景色の値"]')!.value).toBe("#203028");
  selectEditorTheme(m,"oldschool");
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="背景色の値"]')!.value).toBe("#283848");
  m.click("テーマの背景に戻す");
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("");
  expect(m.doc.documentElement.style.getPropertyValue("--color-text-primary")).toBe("#aabbcc");
  m.closeEditor(); openAppearance(m);
  expect(m.doc.querySelector('.chat-input textarea')).toBe(composer);
  expect(m.doc.querySelector('[aria-current="step"]')?.textContent).toBe("金額算定");
});

test("背景色の連続入力は途中のsnapshotで巻き戻らず、色コードの不正入力は反映しない", () => {
  const m = mount(); openAppearance(m); appearanceReply(m,m.latest("get")!,{});
  m.holdViews(true);
  backgroundInput(m,"#283848"); backgroundInput(m,"#384858");
  m.deliverView(m.queuedViews[0]);
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="背景色の値"]')!.value).toBe("#384858");
  m.deliverView(m.queuedViews.at(-1)!);
  m.deliverView(m.queuedViews[0]);
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="背景色の値"]')!.value).toBe("#384858");
  m.holdViews(false);
  backgroundInput(m,"#invalid","背景色の値");
  expect(m.editor!.document.querySelector('[role="alert"]')?.textContent).toContain("色");
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("#384858");
  backgroundInput(m,"#556677","背景色の値");
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("#556677");
});

test("背景色の読込・保存エラーを表示し、再読込まで保存済みの内容を保護する", () => {
  const m = mount(); openAppearance(m);
  appearanceReply(m,m.latest("get")!,{},"外観を読めません");
  expect(m.editor!.document.querySelector('[role="alert"]')?.textContent).toContain("外観を読めません");
  expect(m.editor!.document.querySelector('input[type="color"]')).toBeNull();
  m.click("外観を再読込");
  appearanceReply(m,m.latest("get")!,{"color.surface.bg.base":"#203028"});
  backgroundInput(m,"#283848"); m.click("外観を保存");
  appearanceReply(m,m.latest("save")!,{},"保存できません");
  expect(m.editor!.document.querySelector('[role="alert"]')?.textContent).toContain("保存できません");
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("#283848");
  m.click("保存した背景に戻す");
  expect(m.doc.documentElement.style.getPropertyValue("--color-surface-bg-base")).toBe("#203028");
});

test("ヘッダの背景だけを調整・保存でき、全体の背景へ再び追従させられる", () => {
  const m = mount({...savedPane,last_screen:"estimate-v2"}); openAppearance(m);
  appearanceReply(m,m.latest("get")!,{});
  const style = m.doc.createElement("style"); style.textContent=appStyles; m.doc.head.append(style);
  const header = m.doc.querySelector('.app-header')!;
  const composer = m.doc.querySelector('.chat-input textarea');
  const group = m.editor!.document.querySelector('details[aria-labelledby="appearance-header-title"]');
  expect(group).not.toBeNull();
  group!.querySelector('summary')!.click();
  expect(group!.hasAttribute("open")).toBe(false);
  group!.querySelector('summary')!.click();
  backgroundInput(m,"#283848");
  expect(m.win.getComputedStyle(header).backgroundColor).toBe("#283848");
  backgroundInput(m,"#384858","ヘッダの背景色の値");
  expect(m.win.getComputedStyle(header).backgroundColor).toBe("#384858");
  expect(m.win.getComputedStyle(m.doc.body).backgroundColor).toBe("#283848");
  backgroundInput(m,"#203028");
  expect(m.win.getComputedStyle(header).backgroundColor).toBe("#384858");
  m.click("外観を保存"); const saving = m.latest("save")!;
  expect(saving.values).toMatchObject({"color.surface.bg.base":"#203028","color.header.background":"#384858"});
  appearanceReply(m,saving,saving.values);
  backgroundInput(m,"#445566","ヘッダの背景色の値");
  m.click("保存したヘッダの背景に戻す");
  expect(m.win.getComputedStyle(header).backgroundColor).toBe("#384858");
  m.click("アプリ全体の背景に合わせる");
  expect(m.win.getComputedStyle(header).backgroundColor).toBe("#203028");
  backgroundInput(m,"#283848");
  expect(m.win.getComputedStyle(header).backgroundColor).toBe("#283848");
  expect(appearanceState(m).draft["color.header.background"]).toBeUndefined();
  m.click("外観を保存");
  expect(m.latest("save")!.values["color.header.background"]).toBeUndefined();
  expect(m.doc.querySelector('.chat-input textarea')).toBe(composer);
  expect(m.doc.querySelector('[aria-current="step"]')?.textContent).toBe("金額算定");
});

test("サイドバーの背景だけを調整・保存・復元し、未指定は既存のパネル背景へ戻る", () => {
  const m = mount(); openAppearance(m);
  appearanceReply(m,m.latest("get")!,{"color.surface.bg.subtle":"#202020","color.header.background":"#445566"});
  const style = m.doc.createElement("style"); style.textContent=appStyles; m.doc.head.append(style);
  const sidebar = m.doc.querySelector('.sidebar')!;
  const group = m.editor!.document.querySelector('details[aria-labelledby="appearance-sidebar-title"]');
  expect(group).not.toBeNull();
  group!.querySelector('summary')!.click();
  expect(group!.hasAttribute("open")).toBe(false);
  group!.querySelector('summary')!.click();
  expect(m.win.getComputedStyle(sidebar).backgroundColor).toBe("#202020");
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="サイドバーの背景色の値"]')!.value).toBe("#202020");
  backgroundInput(m,"#283848","サイドバーの背景色の値");
  expect(m.win.getComputedStyle(sidebar).backgroundColor).toBe("#283848");
  expect(m.win.getComputedStyle(m.doc.querySelector('.app-header')!).backgroundColor).toBe("#445566");
  expect(m.win.getComputedStyle(m.doc.body).backgroundColor).toBe("#151515");
  m.click("外観を保存"); const saving = m.latest("save")!;
  expect(saving.values).toMatchObject({"color.sidebar.background":"#283848","color.surface.bg.subtle":"#202020","color.header.background":"#445566"});
  appearanceReply(m,saving,saving.values);
  backgroundInput(m,"#invalid","サイドバーの背景色の値");
  expect([...m.editor!.document.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === "外観を保存")!.disabled).toBe(true);
  m.click("保存したサイドバーの背景に戻す");
  expect(m.editor!.document.querySelector('[role="alert"]')).toBeNull();
  expect(m.win.getComputedStyle(sidebar).backgroundColor).toBe("#283848");
  selectEditorTheme(m,"mint"); appearanceReply(m,m.latest("get")!,{"color.sidebar.background":"#203028"});
  expect(m.win.getComputedStyle(sidebar).backgroundColor).toBe("#203028");
  selectEditorTheme(m,"oldschool");
  expect(m.win.getComputedStyle(sidebar).backgroundColor).toBe("#283848");
  m.closeEditor(); openAppearance(m);
  m.click("標準のサイドバー背景に戻す");
  expect(m.win.getComputedStyle(sidebar).backgroundColor).toBe("#202020");
  m.click("外観を保存");
  expect(m.latest("save")!.values["color.sidebar.background"]).toBeUndefined();
});

test("ヘッダの連続編集と追従への復元は遅い通知で戻らず、テーマ間へ混ざらない", () => {
  const m = mount(); openAppearance(m); appearanceReply(m,m.latest("get")!,{});
  m.holdViews(true);
  backgroundInput(m,"#283848","ヘッダの背景色の値");
  m.click("アプリ全体の背景に合わせる");
  m.deliverView(m.queuedViews[0]);
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="ヘッダの背景色の値"]')!.value).toBe("#151515");
  m.deliverView(m.queuedViews.at(-1)!); m.holdViews(false);
  backgroundInput(m,"#283848","ヘッダの背景色の値");
  selectEditorTheme(m,"mint"); appearanceReply(m,m.latest("get")!,{"color.header.background":"#203028"});
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="ヘッダの背景色の値"]')!.value).toBe("#203028");
  selectEditorTheme(m,"oldschool");
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[aria-label="ヘッダの背景色の値"]')!.value).toBe("#283848");
});

test("Editorからテーマを選ぶと本体・設定へ反映し、保存中の表示とチャットを維持する", () => {
  const m = mount({...savedPane,last_screen:"estimate-v2"}); openAppearance(m);
  appearanceReply(m,m.latest("get")!,{});
  const composer = m.doc.querySelector<HTMLTextAreaElement>('.chat-input textarea')!;
  composer.value="テーマ切替中も残す"; composer.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  const panel = m.editor;
  selectEditorTheme(m,"mint");
  const saving = m.latest("set_theme")!;
  expect(saving).toMatchObject({theme:"mint"});
  expect(m.doc.documentElement.dataset.theme).toBe("mint-dark");
  expect(panel!.document.documentElement.dataset.theme).toBe("mint-dark");
  expect(panel!.document.querySelector('[data-theme-save-status]')?.textContent).toContain("保存中");
  themeReply(m,saving);
  appearanceReply(m,m.latest("get")!,{});
  expect(panel!.document.querySelector('[data-theme-save-status]')?.textContent).not.toContain("保存中");
  expect(m.doc.querySelector('input[name="theme"][value="mint"]')?.hasAttribute('checked') || m.doc.querySelector<HTMLInputElement>('input[name="theme"][value="mint"]')?.checked).toBe(true);
  expect(m.editor).toBe(panel);
  expect(m.doc.querySelector('.chat-input textarea')).toBe(composer);
  expect(composer.value).toBe("テーマ切替中も残す");
  expect(m.doc.querySelector('[aria-current="step"]')?.textContent).toBe("金額算定");
  expect(m.latest("submit")).toBeUndefined();
  m.closeEditor(); openAppearance(m);
  expect(m.editor!.document.querySelector<HTMLInputElement>('input[name="editor-theme"][value="mint"]')?.checked).toBe(true);
});

test("Editorでテーマ保存失敗を表示し、選び直した後の古い応答を混ぜない", () => {
  const m = mount(); openAppearance(m);
  selectEditorTheme(m,"mint"); const first = m.latest("set_theme")!;
  themeReply(m,first,"テーマを保存できません");
  expect(m.editor!.document.querySelector('[role="alert"]')?.textContent).toContain("テーマを保存できません");
  expect(m.doc.documentElement.dataset.theme).toBe("oldschool-dark");
  selectEditorTheme(m,"sora"); const second = m.latest("set_theme")!;
  themeReply(m,first);
  expect(m.editor!.document.querySelector('[data-theme-save-status]')?.textContent).toContain("保存中");
  expect(m.doc.documentElement.dataset.theme).toBe("sora-dark");
  themeReply(m,second);
  expect(m.editor!.document.querySelector('[data-theme-save-status]')?.textContent).not.toContain("保存中");
  expect(m.editor!.document.querySelector('[role="alert"]')).toBeNull();
});

test("過去版を選んで数量・単価・包含範囲を比較し、遅い応答では戻らない", () => {
  const m = mount();
  m.choosePackage("estimate-v2");
  m.reply(m.latest("estimate_read")!, null);
  m.select("older");
  const fixture = (request: Record<string, any>, revision: number, comparison: boolean) => {
    const item = (old: boolean) => ({id:"item",name:"土間A",category:"躯体",spec:"床",quantity:old ? 2 : 3,unit:"m3",unit_price:old ? 100 : 150,base_price:null,amount:old ? 200 : 450,note:"",confidence:"assumed",source:"manual",sources:[],quantity_confidence:null,price_basis:{kind:"manual",confidence:"assumed",source:"見積",version:"1",scope:old ? "材料のみ" : "材工"}});
    const session = (revision: number, old: boolean) => ({id:"older",project_name:"採用案",revision,updated_at:"",snapshot_id:null,documents:[],flags:[],items:[item(old)]});
    m.emit("gfp:estimate-workspace", {...request,view:{sessions:[{id:"older",project_name:"採用案",revision:3}],session:session(revision,revision===2),comparison:comparison ? session(2,true) : null,versions:[{revision:3,updated_at:"",project_name:"採用案"},{revision:2,updated_at:"",project_name:"採用案"}],archived:true,historical:revision===2,error:null}});
  };
  fixture(m.latest("estimate_read")!,3,false);
  const choose = (label: string, value: string) => {
    const select = m.doc.querySelector<HTMLSelectElement>(`select[aria-label="${label}"]`);
    expect(select, label).not.toBeNull(); select!.value = value;
    select!.dispatchEvent(new m.win.Event("change",{bubbles:true}));
  };
  choose("表示する版","2"); const past = m.latest("estimate_read")!;
  expect(past.revision).toBe(2);
  fixture(past,2,false);
  expect(m.doc.querySelector(".estimate-workspace")!.textContent).toContain("過去版・閲覧専用");
  choose("表示する版",""); const latest = m.latest("estimate_read")!;
  fixture(latest,3,false);
  choose("比較元の版","2"); const compare = m.latest("estimate_read")!;
  expect(compare.compare_revision).toBe(2);
  fixture(past,2,false);
  fixture(compare,3,true);
  const table = m.doc.querySelector('[aria-label="版の比較"]')!;
  expect(table.textContent).toContain("2 → 3");
  expect(table.textContent).toContain("100 → 150");
  expect(table.textContent).toContain("材料のみ → 材工");
  expect(m.messages.filter(x => /update|save|send/.test(x.cmd?.type ?? ""))).toHaveLength(0);
});
function documentWorkspace() {
  const m=mount();m.choosePackage("estimate-v2");m.reply(m.latest("estimate_read")!,null);m.select("older");
  const session={id:"older",project_name:"採用案",revision:3,documents:[{id:"doc",filename:"図面.pdf",source_path:"図面.pdf",sha256:"a".repeat(64)}],
    items:[{id:"item",name:"土間",category:"躯体",spec:"",quantity:1,unit:"m2",unit_price:0,base_price:null,amount:0,note:"",confidence:"assumed",source:"manual",
      sources:[{document_id:"doc",page:2,region:{x0:0.1,y0:0.2,x1:0.5,y1:0.6},drawing_no:"S-01",note:"出典"},{document_id:"missing",page:1,region:null}]}],flags:[]};
  const show=()=>m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view:{sessions:[{id:"older",project_name:"採用案",revision:3},{id:"newer",project_name:"比較案",revision:1}],session,error:null,archived:true,
    document_states:[{document_id:"doc",adopted:"available",current:"changed",adopted_error:null,current_error:null}],versions:[{revision:3,project_name:"採用案",updated_at:""}]}});
  show();return {...m,show};
}
test("U5: 採用PDFと現在原本を区別し、読取履歴を捏造せず相談とSTEPを維持する",()=>{
  const m=documentWorkspace();
  expect(m.doc.body.textContent).toContain("読取履歴未記録");
  expect(m.doc.body.textContent).toContain("差替え");
  m.click("採用PDFを開く");const adopted=m.latest("estimate_document")!;
  expect(adopted).toMatchObject({project_id:"case-a",session_id:"older",revision:3,document_id:"doc",original:"adopted",page:1});
  m.emit("gfp:estimate-document",{...adopted,png:"data:image/png;base64,YQ==",pages:3,error:null});
  expect(m.doc.querySelector('.estimate-document-viewer img')?.getAttribute("src")).toBe("data:image/png;base64,YQ==");
  m.click("資料について相談する");const input=m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(input.value).toContain("図面.pdf");const draft=input.value;
  m.click("PDFを閉じる");m.emit("gfp:estimate-document",{...adopted,png:"data:image/png;base64,b2xk",pages:3,error:null});
  expect(m.doc.querySelector('.estimate-document-viewer')).toBeNull();
  expect(input.value).toBe(draft);
  expect(m.doc.querySelector<HTMLSelectElement>('[aria-label="積算案"]')!.value).toBe("older");
  m.click("現在原本を開く");expect(m.latest("estimate_document")!.original).toBe("current");
  m.click("数量拾い");m.click("数量の出典を開く");const ref=m.latest("estimate_document")!;
  expect(ref).toMatchObject({page:2,original:"adopted"});
  m.emit("gfp:estimate-document",{...ref,png:"data:image/png;base64,cmVm",pages:3,error:null});
  expect(m.doc.querySelector('[aria-label="保存された出典領域"]')).not.toBeNull();
  expect(m.doc.body.textContent).toContain("出典資料の参照先がありません");
  expect(m.doc.body.textContent).toContain("missing");
  expect(m.latest("confirmation_update")).toBeUndefined();expect(m.latest("submit")).toBeUndefined();
});
test("U5: 資料描画の全対象キーと要求IDを照合し、切替と閉じるで古い画像を破棄する",()=>{
  const m=documentWorkspace();m.click("採用PDFを開く");const req=m.latest("estimate_document")!;
  for (const patch of [{project_id:"case-b"},{session_id:"newer"},{revision:9},{document_id:"other"},{original:"current"},{page:2},{request_id:"stale"}]) {
    m.emit("gfp:estimate-document",{...req,...patch,png:"data:image/png;base64,b2xk",pages:3,error:null});
    expect(m.doc.querySelector('.estimate-document-viewer img')).toBeNull();
  }
  m.emit("gfp:estimate-document",{...req,png:null,pages:null,error:"採用PDFが不足しています"});
  expect(m.doc.body.textContent).toContain("採用PDFが不足しています");
  m.click("再試行");const retry=m.latest("estimate_document")!;expect(retry.request_id).not.toBe(req.request_id);
  m.emit("gfp:estimate-document",{...req,png:"data:image/png;base64,b2xk",pages:3,error:null});
  expect(m.doc.querySelector('.estimate-document-viewer img')).toBeNull();
  m.select("newer");m.reply(m.latest("estimate_read")!,"newer");
  m.emit("gfp:estimate-document",{...retry,png:"data:image/png;base64,b2xk",pages:3,error:null});
  expect(m.doc.querySelector('.estimate-document-viewer')).toBeNull();
});

test("U5: 一覧から開いたPDFと保存出典領域を画面内へ案内する",()=>{
  const m=documentWorkspace();const revealed:string[]=[];
  m.win.HTMLElement.prototype.scrollIntoView=function(){revealed.push(this.getAttribute("aria-label")??"");};
  m.click("採用PDFを開く");
  expect(revealed).toContain("資料の閲覧");
  revealed.length=0;m.click("現在原本を開く");expect(revealed).toContain("資料の閲覧");
  m.click("数量拾い");m.click("数量の出典を開く");const req=m.latest("estimate_document")!;
  m.emit("gfp:estimate-document",{...req,png:"data:image/png;base64,YQ==",pages:2,error:null});
  const img=m.doc.querySelector('.estimate-document-viewer img')!;
  img.dispatchEvent(new m.win.Event("load"));
  expect(revealed).toContain("保存された出典領域");
});
test("名前付き外観を作成・切替し、fujiの未保存下書きとチャットを保持する", () => {
  const m = mount(); openAppearance(m);
  expect(m.messages.some(message => message.kind === "appearance" && message.cmd.type === "list")).toBe(true);
  appearanceReply(m,m.latest("get")!,{"color.surface.bg.base":"#08141b"});
  const composer = m.doc.querySelector(".chat-input textarea");
  changeTextColor(m,"#aabbcc");
  appearanceAction(m,{intent:"create_preset",name:"evening"});
  const create = m.latest("create")!;
  expect(create).toBeDefined();
  expect(create.preset).toBe("evening");
  expect(create.values["color.text.primary"]).toBe("#aabbcc");
  changeTextColor(m,"#ccddee");
  m.emit("gfp:appearance",{...create,presets:{fuji:"oldschool",default:"oldschool",evening:"oldschool"},selected:"evening",error:null});
  expect(m.latest("state")!.state.preset).toBe("evening");
  expect(appearanceState(m).saved["color.text.primary"]).toBe("#aabbcc");
  appearanceAction(m,{intent:"choose_preset",name:"fuji"});
  const select = m.latest("select")!;
  m.emit("gfp:appearance",{...select,presets:{fuji:"oldschool",default:"oldschool",evening:"oldschool"},selected:"fuji",error:null});
  expect(appearanceState(m).draft["color.text.primary"]).toBe("#ccddee");
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(m.editor!.document.querySelector('select[aria-label="保存した外観"]')).not.toBeNull();
 });

test("現在の外観をdefaultへ明示保存し、fujiの選択・保存中の追加編集を保つ", () => {
  const m = mount(); openAppearance(m);
  appearanceReply(m,m.latest("get")!,{"color.surface.bg.base":"#08141b"});
  changeTextColor(m,"#aabbcc");
  appearanceAction(m,{intent:"update_default"});
  const save = m.latest("save");
  expect(save).toBeDefined();
  expect(save).toMatchObject({preset:"default",theme:"oldschool",values:{"color.text.primary":"#aabbcc"}});
  changeTextColor(m,"#ccddee");
  m.emit("gfp:appearance",{...save,presets:{fuji:"oldschool",default:"oldschool"},selected:"fuji",error:null});
  expect(m.editor!.document.body.textContent).toContain("defaultに現在の外観を保存しました");
  expect(m.latest("state")!.state.preset).toBe("fuji");
  expect(appearanceState(m).draft["color.text.primary"]).toBe("#ccddee");
  appearanceAction(m,{intent:"choose_preset",name:"default"});
  const select = m.latest("select")!;
  m.emit("gfp:appearance",{...select,presets:{fuji:"oldschool",default:"oldschool"},selected:"default",error:null});
  expect(appearanceState(m).saved["color.text.primary"]).toBe("#aabbcc");
});

test("名前の重複・作成失敗・切替後の古い操作で保存済み外観を壊さない", () => {
  const m = mount(); openAppearance(m);
  appearanceReply(m,m.latest("get")!,{"color.surface.bg.base":"#08141b"});
  appearanceAction(m,{intent:"create_preset",name:"fuji"});
  expect(m.latest("create")).toBeUndefined();
  expect(m.editor!.document.body.textContent).toContain("既存と異なる名前");
  appearanceAction(m,{intent:"create_preset",name:"night"});
  const create = m.latest("create")!;
  m.emit("gfp:appearance",{...create,error:"保存できません"});
  expect(m.latest("state")!.state.preset).toBe("fuji");
  expect(m.editor!.document.body.textContent).toContain("保存できません");
  changeTextColor(m,"#aabbcc");
  const old = m.editorMessages.at(-1)!.cmd.action;
  appearanceAction(m,{intent:"choose_preset",name:"default"});
  const choose = m.latest("select")!;
  m.emit("gfp:appearance",{...choose,presets:{fuji:"oldschool",default:"oldschool"},selected:"default",error:null});
  appearanceReply(m,m.latest("get")!,{});
  m.emit("gfp:appearance-action",{...old,seq:old.seq+100,value:"#ff0000"});
  expect(appearanceState(m).draft).toEqual({});
  m.emit("gfp:appearance",{...create,presets:{fuji:"oldschool",default:"oldschool",night:"oldschool"},selected:"night",error:null});
  expect(m.latest("state")!.state.preset).toBe("default");
});

test("案件追加は直接OSフォルダ選択を要求し、選択後にだけ作成を受け付ける", () => {
  const m = mount();
  const add = m.doc.querySelector<HTMLButtonElement>('[aria-label="案件を追加"]')!;
  add.click();
  expect(m.latest("pick_case_dir")).toEqual({type:"pick_case_dir"});
  expect(m.doc.querySelector(".sidebar-new-form")).toBeNull();
  expect(m.latest("create_project")).toBeUndefined();
  // OS側のキャンセルでは結果イベントが来ない。選択時だけフォームを表示する。
  m.emit("gfp:case-dir-picked", {path:"/tmp/new-case",suggested_name:"新規案件"});
  expect(m.doc.querySelector<HTMLInputElement>(".sidebar-new-name")!.placeholder).toBe("新規案件");
  expect(m.latest("create_project")).toBeUndefined();
  const input = m.doc.querySelector<HTMLInputElement>(".sidebar-new-name")!;
  input.value = "案件名の下書き";
  input.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  add.click();
  expect(m.messages.filter(message => message.cmd?.type === "pick_case_dir")).toHaveLength(2);
  expect(m.doc.querySelector<HTMLInputElement>(".sidebar-new-name")!.value).toBe("案件名の下書き");
  m.click("キャンセル");
  expect(m.doc.querySelector(".sidebar-new-form")).toBeNull();
  expect(m.latest("create_project")).toBeUndefined();
  add.click();
  m.emit("gfp:case-dir-picked", {path:"/tmp/next-case",suggested_name:"別の案件"});
  m.click("＋ 案件を作成");
  const requested=m.messages.filter(x=>x.kind==="caseopen").at(-1)!;
  expect(requested).toMatchObject({name:"別の案件",path:"/tmp/next-case"});
  expect(m.doc.querySelector(".sidebar-new-form")).not.toBeNull();
  m.emit("gfp:case-open",{request_id:requested.request_id,project_id:"new",path:"/tmp/next-case"});
  expect(m.doc.querySelector(".sidebar-new-form")).toBeNull();
});
test("Cmd+Shift+[で左サイドバーを開閉し、チャット入力とボタン状態を保つ", () => {
  const m = mount();
  const sidebar = m.doc.querySelector<HTMLElement>("#app-sidebar")!;
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "入力を残す";
  composer.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  const toggle = (key: string, extra: Record<string,unknown> = {}) => {
    const event = new m.win.KeyboardEvent("keydown",{key,metaKey:true,shiftKey:true,bubbles:true,cancelable:true,...extra});
    composer.dispatchEvent(event); return event;
  };
  expect(sidebar.hidden).toBe(false);
  expect(toggle("[").defaultPrevented).toBe(true);
  expect(sidebar.hidden).toBe(true);
  expect(m.doc.querySelector('[aria-label="サイドバーを開く"]')?.getAttribute("aria-expanded")).toBe("false");
  toggle("{",{repeat:true});
  expect(sidebar.hidden).toBe(true);
  toggle("{");
  expect(sidebar.hidden).toBe(false);
  for (const extra of [{shiftKey:false},{metaKey:false},{ctrlKey:true},{altKey:true},{isComposing:true}]) {
    expect(toggle("[",extra).defaultPrevented).toBe(false);
    expect(sidebar.hidden).toBe(false);
  }
  const handled = new m.win.KeyboardEvent("keydown",{key:"[",metaKey:true,shiftKey:true,bubbles:true,cancelable:true});
  handled.preventDefault(); composer.dispatchEvent(handled);
  expect(sidebar.hidden).toBe(false);
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(composer.value).toBe("入力を残す");
  m.doc.querySelector<HTMLButtonElement>('[aria-label="サイドバーを閉じる"]')!.click();
  expect(sidebar.hidden).toBe(true);
  toggle("[");
  expect(sidebar.hidden).toBe(false);
 });
test("Box Driveは必要時だけCenterに開き、チャットを保持して設定へ移れる", () => {
  const m=mount();
  expect(m.messages.filter(x=>["box","boxbrowse"].includes(x.kind))).toHaveLength(0);
  const composer=m.doc.querySelector(".chat-input textarea");
  const drive=m.doc.querySelector<HTMLButtonElement>('[aria-label="Box Driveを開く"]');
  expect(drive).not.toBeNull(); drive!.click();
  expect(m.messages.filter(x=>x.kind==="boxbrowse").at(-1)).toMatchObject({folder_id:"drive:"});
  expect(m.latest("attach")).toBeUndefined();
  m.click("案件画面に戻る");
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(m.doc.querySelector(".sidebar .sidebar-conn")).toBeNull();
  m.doc.querySelector<HTMLButtonElement>('[aria-label="アプリの設定"]')!.click();
  expect(m.doc.querySelector("dialog")!.textContent).toContain("ストレージ");
  expect(m.doc.querySelector("dialog")!.textContent).toContain("ツール");
  expect(m.messages.filter(x=>x.kind==="drivesettings").at(-1)).toMatchObject({action:"get"});
});
test("旧形式は追加前に変換確認し、元のパスと検査結果を付けて明示要求する", () => {
  const m=mount();
  m.emit("gfp:case-dir-picked",{path:"/tmp/legacy",suggested_name:"旧案件"});
  m.doc.querySelector<HTMLButtonElement>(".sidebar-new")!.click();
  const request=m.messages.filter(x=>x.kind==="caseopen").at(-1)!;
  expect(request).toBeDefined(); expect(request).toMatchObject({path:"/tmp/legacy"});
  m.emit("gfp:case-open",{request_id:request.request_id,path:"/tmp/legacy",legacy:true,fingerprint:"checked"});
  expect(m.latest("attach")).toBeUndefined();
  expect(m.doc.body.textContent).toContain("元データはバックアップに残ります");
  m.click("変換して開く");
  const convert=m.messages.filter(x=>x.kind==="caseopen").at(-1)!;
  expect(convert).toMatchObject({path:"/tmp/legacy",fingerprint:"checked",convert:true});
  m.emit("gfp:case-open",{request_id:request.request_id,project_id:"stale",path:"/tmp/wrong"});
  expect(m.doc.body.textContent).not.toContain("/tmp/wrong");
  m.emit("gfp:case-open",{request_id:convert.request_id,error:"変更されました"});
  expect(m.doc.body.textContent).toContain("変更されました");
});


test("旧積算の画面設定を復元しても6STEPへ入り、案IDとチャット設定を保持する", () => {
  for (const old of ["estimate-tool", "extract", "estimate", "refine", "deliver"]) {
    const m=mount({last_screen:old,estimate_session_id:"older",estimate_step:"pricing",companion_open:true,companion_side:"left"});
    expect(m.doc.querySelector('.estimate-workspace'),old).not.toBeNull();
    expect(m.doc.querySelector<HTMLButtonElement>('[aria-label="画面を切り替え"]')!.dataset.screen).toBe("estimate-v2");
    expect(m.latest("estimate_read")).toMatchObject({project_id:"case-a",session_id:"older"});
    expect(m.doc.querySelector('[aria-current="step"]')?.textContent).toContain("金額算定");
    expect(m.messages.filter(r=>r.cmd?.type==="workflow" && r.cmd.action.type==="save")).toHaveLength(0);
  }
});

const estimateWorkTask = {id:"estimate-task",tool:"estimate",title:"土間の積算",instructions:"厚さを図面で照合",status:"doing",source:{file:"平面.pdf",page:2,snapshot_id:"snapshot-a",sha256:"abc"},origin_task_id:"cad-task",created_at:"today",updated_at:"today"};
const cadWorkTask = {...estimateWorkTask,id:"cad-task",tool:"cad",title:"平面図の確認",origin_task_id:null};
function replyTasks(m: ReturnType<typeof mount>, tasks=[cadWorkTask,estimateWorkTask], error: string|null=null) {
  const req=m.latest("workflow")!;
  m.emit("gfp:workflow",{...req,error,data:error ? null : {ledger:{version:1,revision:7,tasks},gfp_dir:"/case-a/GFP",box_source:null}});
}

test("ホームの積算タスクは新しい積算内で開き、保存失敗と画面往復でも下書きを保持する", () => {
  const m=mount();replyTasks(m);
  m.click("積算 · 土間の積算進行中");
  const panel=m.doc.querySelector<HTMLDetailsElement>('.estimate-workspace details.estimate-work-tasks');
  expect(panel).not.toBeNull();expect(panel!.open).toBe(true);
  const title=panel!.querySelector<HTMLInputElement>('[name="task-title"]')!;
  expect(title.value).toBe("土間の積算");
  title.value="土間の積算・修正中";title.dispatchEvent(new m.win.Event('input',{bubbles:true}));
  panel!.querySelector('form')!.dispatchEvent(new m.win.Event('submit',{bubbles:true,cancelable:true}));
  expect(m.latest("workflow")).toMatchObject({project_id:"case-a",action:{type:"save",expected_revision:7,id:"estimate-task",task:{tool:"estimate",title:"土間の積算・修正中",source:estimateWorkTask.source,origin_task_id:"cad-task"}}});
  replyTasks(m,[],"保存競合");
  expect(panel!.textContent).toContain("保存競合");
  m.choosePackage("cad");m.choosePackage("estimate-v2");
  expect(m.doc.querySelector<HTMLInputElement>('.estimate-work-tasks [name="task-title"]')?.value).toBe("土間の積算・修正中");
  expect(m.messages.filter(r=>r.cmd?.type==="workflow" && r.cmd.action.type==="load")).toHaveLength(1);
});

test("CADから新しい積算へ資料と元タスクを引き継ぎ、案とSTEPとチャット下書きを保つ", () => {
  const m=mount({last_screen:"project",estimate_session_id:"older",estimate_step:"quantities",companion_open:true});replyTasks(m);
  const composer=m.doc.querySelector<HTMLTextAreaElement>('.chat-input textarea')!;
  composer.value="相談の下書き";composer.dispatchEvent(new m.win.Event('input',{bubbles:true}));
  m.click("図面 · 平面図の確認進行中");m.click("積算に引き継ぐ");
  const panel=m.doc.querySelector<HTMLDetailsElement>('.estimate-workspace details.estimate-work-tasks');
  expect(panel?.open).toBe(true);
  expect(panel!.querySelector<HTMLInputElement>('[name="task-title"]')!.value).toBe("平面図の確認 の積算");
  expect(panel!.textContent).toContain("引継ぎ元: 平面図の確認");
  expect(m.latest("estimate_read")).toMatchObject({session_id:"older"});
  expect(m.doc.querySelector('[aria-current="step"]')?.textContent).toContain("数量拾い");
  expect(composer.value).toBe("相談の下書き");
  panel!.querySelector('form')!.dispatchEvent(new m.win.Event('submit',{bubbles:true,cancelable:true}));
  expect(m.latest("workflow")).toMatchObject({action:{type:"save",task:{tool:"estimate",source:cadWorkTask.source,origin_task_id:"cad-task"}}});
});
 test("前提の下書き保存と採用は別操作で、案移動と応答不明でも入力・再送を保持する", () => {
  const m=mount();m.choosePackage("estimate-v2");m.reply(m.latest("estimate_read")!,null);m.select("older");
  let premises:any[]=[];
  const show=(id="older",rev=3,historical=false)=>m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view:{
    sessions:[{id:"older",project_name:"採用案",revision:rev},{id:"newer",project_name:"比較案",revision:3}],
    session:{id,project_name:id,revision:rev,documents:[],items:[],flags:[],confirmations:[],premises:id==="older"?premises:[],premise_reviews:[]},error:null,
    versions:[{revision:3,updated_at:"",project_name:id},{revision:rev,updated_at:"",project_name:id}],historical,
    confirmation_state:{target:{project_id:"p",session_id:id},current:{revision:rev,head:null}}}});
  const fill=(label:string,value:string)=>{const f=m.doc.querySelector<HTMLTextAreaElement>(`[aria-label="${label}"]`)!;expect(f,label).not.toBeNull();f.value=value;f.dispatchEvent(new m.win.Event("input",{bubbles:true}));};
  show();m.click("前提整理");fill("前提の見出し","床の範囲");fill("前提の内容","本体床を対象");fill("前提の根拠","回答に基づく仮定");
  m.click("資料確認");m.click("前提整理");expect(m.doc.querySelector<HTMLInputElement>('[aria-label="前提の見出し"]')!.value).toBe("床の範囲");
  m.click("下書きを保存");const save=m.latest("premise_update")!;
  expect(save.request.intent.kind).toBe("premise.save");expect(save.request.expected.revision).toBe(3);
  m.select("newer");show("newer");fill("前提の見出し","B案の下書き");
  const result=(attempt:any,error:string|null)=>m.emit("gfp:premise-saved",{...attempt,operation_id:attempt.request.operation_id,error,receipt:error?null:{target:attempt.request.target,current:{revision:4,head:null},applied:{revision:4,head:null},already_applied:false}});
  const read=m.latest("estimate_read");result(save,null);expect(m.latest("estimate_read")).toBe(read);
  expect(m.doc.querySelector<HTMLInputElement>('[aria-label="前提の見出し"]')!.value).toBe("B案の下書き");
  premises=[{id:save.request.intent.data.id,draft:save.request.intent.data.draft,adopted:null,review_item_ids:[]}];
  m.select("older");show("older",4);expect(m.doc.body.textContent).toContain("未採用");
  m.click("保存済み下書きを採用");const adopt=m.latest("premise_update")!;
  expect(adopt.request.intent).toMatchObject({kind:"premise.adopt",data:{id:premises[0].id}});
  result(adopt,"保存結果不明");m.click("前提の現在版を読み直す");show("older",6);
  m.click("前提の同じ操作を照合");const retry=m.latest("premise_update")!;
  expect(retry.request).toEqual(adopt.request);expect(retry.request_id).not.toBe(adopt.request_id);
  result(retry,"採用の根拠が空です");m.click("前提の現在版を読み直す");show("older",4);
  m.click("入力を保持して新しい操作を準備");m.click("保存済み下書きを採用");
  expect(m.latest("premise_update")!.request.operation_id).not.toBe(retry.request.operation_id);
  m.select("newer");show("newer");expect(m.doc.querySelector<HTMLInputElement>('[aria-label="前提の見出し"]')!.value).toBe("B案の下書き");
  const versions=m.doc.querySelector<HTMLSelectElement>('[aria-label="表示する版"]')!;versions.value="3";versions.dispatchEvent(new m.win.Event("change",{bubbles:true}));show("newer",3,true);
  expect(m.doc.querySelector('[aria-label="前提の見出し"]')).toBeNull();
 });

test("採用時の根拠と版を表示し、未保存の訂正を採用せず対象明細だけを要確認にする",()=>{
  const m=mount();m.choosePackage("estimate-v2");m.reply(m.latest("estimate_read")!,null);m.select("older");
  const content={title:"床の前提",statement:"120mmを仮定",application:"1階",scope:{kind:"items",ids:["floor"]},status:"provisional",evidence:"設計照会",confirmation_ids:["answer"],sources:[{document_id:"pdf",page:2,region:null,note:"旧資料の面積表",drawing_no:"A-01"}]};
  const adopted={content,revision:4,answers:[{id:"answer",question:"床の厚さ",answer:{text:"120mm",status:"provisional"}}],documents:[{source:content.sources[0],filename:"採用時.pdf",sha256:"a".repeat(64),size:10}]};
  const record={id:"premise",draft:content,adopted,review_item_ids:["floor"]};
  const item=(id:string)=>({id,name:id,category:"床",quantity:12,unit:"m2",unit_price:100,amount:1200,sources:[],note:"",spec:"",confidence:"confirmed"});
  const view={sessions:[{id:"older",project_name:"採用案",revision:6}],session:{id:"older",project_name:"採用案",revision:6,documents:[{id:"pdf",filename:"現在版.pdf"},{id:"other-pdf",filename:"別資料.pdf"}],items:[item("floor"),item("other")],flags:[],confirmations:[],premises:[record],premise_reviews:[{premise_id:"premise",draft_changed:false,scope_unknown:false,review_item_ids:["floor"],missing_item_ids:[],changed_confirmation_ids:["answer"],changed_document_ids:["pdf"]}]},error:null,archived:true,confirmation_state:{target:{project_id:"p",session_id:"older"},current:{revision:6,head:null}}};
  m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view});m.click("前提整理");
  expect(m.doc.body.textContent).toContain("採用後の回答・資料参照に変更または欠落");
  m.click("下書きを編集");const field=m.doc.querySelector<HTMLTextAreaElement>('[aria-label="前提の内容"]')!;field.value="150mmへ訂正案";field.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  expect([...m.doc.querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent==="保存済み下書きを採用")!.disabled).toBe(true);
  expect(m.doc.querySelector('.premise-snapshot')!.textContent).toContain("120mmを仮定");
  const source=m.doc.querySelector<HTMLSelectElement>('[aria-label="前提の資料"]')!;
  source.value="other-pdf";source.dispatchEvent(new m.win.Event("change",{bubbles:true}));
  const page=m.doc.querySelector<HTMLInputElement>('[aria-label="前提のページ"]')!;
  expect(page.value).toBe("1");
  page.value="12";page.dispatchEvent(new m.win.Event("input",{bubbles:true}));
  expect(m.doc.querySelector('[aria-label="前提のページ"]')===page).toBe(true);
  m.click("下書きを保存");
  expect(m.latest("premise_update")!.request.intent.data.draft.sources[0]).toEqual({document_id:"other-pdf",page:12,region:null,note:null,drawing_no:null});
  m.click("採用時の出典を開く");expect(m.latest("estimate_document")).toMatchObject({revision:4,document_id:"pdf",page:2,original:"adopted"});
  m.click("数量拾い");
  expect(m.doc.querySelector('[aria-label="数量の詳細"]')!.textContent).toContain("前提の採用・訂正により要確認");
  m.doc.querySelector<HTMLButtonElement>('[data-quantity-item="other"]')!.click();
  expect(m.doc.querySelector('[aria-label="数量の詳細"]')!.textContent).not.toContain("前提の採用・訂正により要確認");
});
function strategyFixture() {
  const m=mount();m.choosePackage("estimate-v2");m.reply(m.latest("estimate_read")!,null);m.select("older");
  // KDL/JSONの返却ではキー順が入力時と異なる。値が同じなら未保存と判定しない。
  const content={hold_policy:"厚さ未回答は保留",summary:"1階の床を先に整理",work_order:["資料と条件の確認","床の数量拾い"]};
  const basis={documents:[{id:"pdf",filename:"保存時.pdf",sha256:null,size:null,source_path:null}],reading_status:"unrecorded",premises:[{id:"premise",draft:{title:"厚さ",statement:"未回答",scope:{kind:"unspecified"},status:"on_hold",evidence:"",application:"",sources:[],confirmation_ids:[]},adopted:null,review_item_ids:[]}],confirmations:[{id:"question",question:"厚さは?",evidence:"",item_ids:[],answer:null}],premise_reviews:[],items:[{id:"floor",name:"保存時の床"}]};
  const draft={content,source_revision:3,saved_revision:4,basis};
  const equal={documents_changed:false,premises_changed:false,confirmations_changed:false,items_changed:false,unknown_document_ids:["pdf"]};
  const show=(strategy:any=null,rev=3,id="older",review:any={draft:equal,confirmed:null,draft_changed:false})=>m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view:{sessions:[{id:"older",project_name:"採用案",revision:rev},{id:"newer",project_name:"比較案",revision:3}],session:{id,project_name:id,revision:rev,documents:[],items:[],flags:[],confirmations:[],premises:[],strategy,strategy_review:strategy?review:null},error:null,archived:true,versions:[{revision:3,updated_at:"",project_name:id}],confirmation_state:{target:{project_id:"p",session_id:id},current:{revision:rev,head:null}}}});
  const fill=(label:string,value:string)=>{const f=m.doc.querySelector<HTMLTextAreaElement>(`[aria-label="${label}"]`);expect(f,label).not.toBeNull();f!.value=value;f!.dispatchEvent(new m.win.Event("input",{bubbles:true}));};
  const result=(attempt:any,error:string|null)=>m.emit("gfp:strategy-saved",{...attempt,operation_id:attempt.request.operation_id,error,receipt:error?null:{target:attempt.request.target,current:{revision:4,head:null},applied:{revision:4,head:null},already_applied:false}});
  const button=(text:string)=>[...m.doc.querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent===text)!;
  show();m.click("方針まとめ");
  return {...m,content,basis,draft,equal,show,fill,result,button};
}

test("方針は下書き保存と確定を分け、案切替・遅延応答・同一版エラー後も入力を保持する",()=>{
  const m=strategyFixture();
  m.fill("方針の本文",m.content.summary);m.fill("方針の作業順",m.content.work_order.join("\n")+"\n");m.fill("方針の保留の扱い",m.content.hold_policy);
  expect(m.doc.querySelector<HTMLTextAreaElement>('[aria-label="方針の作業順"]')!.value.endsWith("\n")).toBe(true);
  m.click("方針の下書きを保存");const save=m.latest("strategy_update")!;
  expect(save.request).toMatchObject({expected:{revision:3},intent:{kind:"strategy.save",data:{content:m.content}}});
  m.select("newer");m.show(null,3,"newer");m.fill("方針の本文","別案の入力");
  const read=m.latest("estimate_read");m.result(save,null);expect(m.latest("estimate_read")).toBe(read);
  expect(m.doc.querySelector<HTMLTextAreaElement>('[aria-label="方針の本文"]')!.value).toBe("別案の入力");
  m.select("older");m.show({draft:m.draft,confirmed:null},4);
  expect(m.doc.body.textContent).toContain("下書き・未確定");m.click("保存済み方針を確定");const confirm=m.latest("strategy_update")!;
  expect(confirm.request.intent).toMatchObject({kind:"strategy.confirm",data:{}});
  m.result(confirm,"結果不明");m.click("方針の現在版を読み直す");m.show({draft:m.draft,confirmed:null},4);
  m.click("方針の同じ操作を照合");const retry=m.latest("strategy_update")!;
  expect(retry.request).toEqual(confirm.request);expect(retry.request_id).not.toBe(confirm.request_id);
  m.result(retry,"同一版の検証エラー");m.click("方針の現在版を読み直す");m.show({draft:m.draft,confirmed:null},4);
  m.click("方針の入力を保持して新しい操作を準備");m.fill("方針の本文","訂正した入力");m.click("方針の下書きを保存");
  expect(m.latest("strategy_update")!.request.operation_id).not.toBe(retry.request.operation_id);
  m.select("newer");m.show(null,3,"newer");expect(m.doc.querySelector<HTMLTextAreaElement>('[aria-label="方針の本文"]')!.value).toBe("別案の入力");
  const versions=m.doc.querySelector<HTMLSelectElement>('[aria-label="表示する版"]')!;versions.value="3";versions.dispatchEvent(new m.win.Event("change",{bubbles:true}));m.show(null,3,"newer");
  expect(m.doc.querySelector('[aria-label="方針の本文"]')).toBeNull();
});

test("確定基準は保存時の資料・条件を表示し、上流変更でも固定して保存版PDFを開く",()=>{
  const m=strategyFixture();
  const strategy={draft:m.draft,confirmed:{draft:m.draft,revision:5}};
  m.click("再読込");m.show(strategy,8,"older",{draft:{...m.equal,premises_changed:true},confirmed:{...m.equal,premises_changed:true},draft_changed:false});
  const fixed=m.doc.querySelector('[aria-label="確定済みの作業基準"]')!;
  expect(fixed).not.toBeNull();for(const label of ["保存版4","確定版5","読取履歴未記録","未採用","保留","対象不明","未回答","保存時の床","要見直し"])expect(fixed.textContent,label).toContain(label);
  expect(m.button("保存済み方針を確定").disabled).toBe(true);
  expect(m.button("方針の下書きを保存").disabled).toBe(false); // 同じ内容でも根拠を再保存できる
  m.fill("方針の本文","未保存の変更");expect(fixed.textContent).toContain(m.content.summary);expect(fixed.textContent).not.toContain("未保存の変更");
  fixed.querySelector<HTMLButtonElement>('button')!.click();expect(m.latest("estimate_document")).toMatchObject({document_id:"pdf",original:"adopted",revision:4});
});

test("方針のMCP保存値は空白・項目内改行があっても未編集として扱い、本文だけの編集で作業順を変えない",()=>{
  const m=strategyFixture();
  const content={...m.content,work_order:["  資料と条件を確認  ","床を拾う\n注記を残す"]};
  const draft={...m.draft,content};m.click("再読込");m.show({draft,confirmed:null},4);
  expect(m.button("保存済み方針を確定").disabled).toBe(false);
  m.fill("方針の本文","本文だけ訂正");m.click("方針の下書きを保存");
  const save=m.latest("strategy_update")!;expect(save.request.intent.data.content.work_order).toEqual(content.work_order);
  m.result(save,null);m.show({draft:{...draft,content:{...content,summary:"本文だけ訂正"},source_revision:4,saved_revision:5},confirmed:null},5);
  expect(m.button("保存済み方針を確定").disabled).toBe(false);
});
function quantityFixture() {
  const m=mount();m.choosePackage("estimate-v2");m.reply(m.latest("estimate_read")!,null);m.select("older");
  const item=(id:string,quantity:number,evidence:any)=>({id,name:"同じ床",category:"躯体",spec:"",quantity,unit:"m3",unit_price:100,base_price:null,amount:quantity*100,note:id==="a"?"L×W×t=0。控除済みという自由記述":"別対象の根拠",confidence:"confirmed",source:"manual",sources:id==="a"?[{document_id:"pdf",page:2,region:null,drawing_no:"A-01",note:"面積表"}]:[{document_id:"lost",page:0,region:null,drawing_no:null,note:null}],quantity_confidence:null,price_basis:{confidence:"confirmed",source:"価格表",version:"1",region:"",scope:""},quantity_evidence:evidence});
  const items=[item("a",0,{value:0,unit:"m3",confidence:"placeholder",legacy_confidence:"confirmed"}),item("aa",0,{value:null,unit:null,confidence:null,legacy_confidence:null})];
  const show=(request=m.latest("estimate_read")!,id="older",rev=3)=>m.emit("gfp:estimate-workspace",{...request,view:{sessions:[{id:"older",project_name:"採用案",revision:3},{id:"newer",project_name:"別案",revision:3}],session:{id,project_name:id,revision:rev,documents:[{id:"pdf",filename:`版${rev}.pdf`}],items:rev===1?[{...items[0],quantity:7,quantity_evidence:{value:7,unit:"m3",confidence:null,legacy_confidence:"assumed"}}]:items,flags:[{check:"quantity_confirmation",severity:"warn",message:"対象Aの要確認",field:"items.a.quantity"},{check:"quantity_confirmation",severity:"warn",message:"対象AAの要確認",field:"items.aa.quantity"},{check:"geometry",severity:"warn",message:"案全体の確認",field:null}],premises:[],premise_reviews:[{premise_id:"p",review_item_ids:["a"],missing_item_ids:[],scope_unknown:false,changed_confirmation_ids:[],changed_document_ids:[],draft_changed:false}],strategy:null,strategy_review:null},error:null,archived:true,document_states:[{document_id:"pdf",adopted:"available",current:"changed",adopted_error:null,current_error:null}],versions:[{revision:1,updated_at:"",project_name:id},{revision:3,updated_at:"",project_name:id}]}});
  show();m.click("数量拾い");
  const selectItem=(id:string)=>{const el=m.doc.querySelector<HTMLButtonElement>(`button[data-quantity-item="${id}"]`);expect(el).not.toBeNull();el!.click();};
  const detail=()=>m.doc.querySelector('[aria-label="数量の詳細"]')!;
  return {...m,items,show,selectItem,detail};
}

test("数量は対象IDで根拠と不足を辿り、保存0・欠落・単価確度・自由記述を混同しない",()=>{
  const m=quantityFixture();m.selectItem("a");
  expect(m.detail().textContent).toContain("保存値0");expect(m.detail().textContent).toContain("仮置き");
  expect(m.detail().textContent).toContain("単価の確度");expect(m.detail().textContent).toContain("構造化記録なし");
  expect(m.detail().textContent).toContain("未算定・対象外の状態は未記録");expect(m.detail().textContent).toContain("L×W×t=0");
  expect(m.detail().textContent).toContain("対象Aの要確認");expect(m.detail().textContent).not.toContain("対象AAの要確認");
  expect(m.detail().textContent).toContain("前提の採用・訂正により要確認");
  m.click("数量の出典を開く");expect(m.latest("estimate_document")).toMatchObject({session_id:"older",revision:3,document_id:"pdf",page:2,original:"adopted"});
  m.selectItem("aa");expect(m.detail().textContent).toContain("数量欄は未記録");expect(m.detail().querySelector(".quantity-value")!.textContent).not.toContain("保存値0");
  expect(m.detail().textContent).toContain("出典資料の参照先がありません");expect(m.detail().textContent).not.toContain("保管参照あり");expect(m.detail().textContent).toContain("出典ページが不正");
  expect(m.detail().textContent).not.toContain("対象Aの要確認");expect(m.detail().textContent).toContain("対象AAの要確認");
  expect(m.doc.querySelector('[aria-label="資料の閲覧"]')).toBeNull();
  expect(m.messages.filter(x=>/update|submit/.test(x.cmd?.type??""))).toHaveLength(0);
});

test("数量の選択は案と表示版に分離し、履歴の保存値とPDF版を使い遅延応答を捨てる",()=>{
  const m=quantityFixture();m.selectItem("aa");m.click("再読込");const delayed=m.latest("estimate_read")!;
  m.select("newer");m.show(m.latest("estimate_read"),"newer");m.selectItem("a");m.show(delayed,"older");
  expect(m.doc.querySelector<HTMLSelectElement>('[aria-label="積算案"]')!.value).toBe("newer");
  m.click("数量の出典を開く");expect(m.latest("estimate_document")).toMatchObject({session_id:"newer",revision:3});
  m.select("older");m.show();expect(m.detail().textContent).toContain("数量欄は未記録");
  const versions=m.doc.querySelector<HTMLSelectElement>('[aria-label="表示する版"]')!;versions.value="1";versions.dispatchEvent(new m.win.Event("change",{bubbles:true}));m.show(m.latest("estimate_read"),"older",1);
  m.selectItem("a");expect(m.detail().textContent).toContain("7");expect(m.detail().textContent).toContain("数量・単価未分離");
  m.click("数量の出典を開く");expect(m.latest("estimate_document")).toMatchObject({revision:1,document_id:"pdf",page:2});
  expect(m.messages.filter(x=>/update|submit/.test(x.cmd?.type??""))).toHaveLength(0);
});


test("数量詳細は保存した小数を保ち、未取得・PDF不足・基準との関係を同じ保存版で示す",()=>{
  const m=quantityFixture();
  const original=m.items[0];
  for(const value of [200.328,1e-7]) {
    original.quantity_evidence.value=value;m.click("再読込");m.show();
    expect(m.detail().querySelector(".quantity-value")!.textContent).toContain(String(value));
    expect(m.detail().querySelector(".quantity-value")!.textContent).not.toContain("保存値0");
  }
  const base=m.messages.length;
  m.click("再読込");
  const view:any={sessions:[{id:"older",project_name:"採用案",revision:4}],session:{id:"older",project_name:"older",revision:4,documents:[{id:"pdf",filename:"不足.pdf"}],items:[{...original,quantity_evidence:undefined}],flags:[],premises:[],premise_reviews:[{premise_id:"unknown",review_item_ids:[],scope_unknown:true,missing_item_ids:[],changed_confirmation_ids:[],changed_document_ids:[],draft_changed:false}],strategy:{confirmed:{revision:3,draft:{saved_revision:2,content:{summary:"保存時の方針",work_order:[],hold_policy:""},basis:{documents:[],premises:[],premise_reviews:[],confirmations:[],reading_status:"unrecorded",items:[{id:"a",name:"保存時の対象"}]}}}},strategy_review:{confirmed:{premises_changed:true,unknown_document_ids:[]}}},error:null,archived:true,document_states:[{document_id:"pdf",adopted:"unavailable",adopted_error:"採用PDFがありません"}]};
  view.session.strategy.draft=view.session.strategy.confirmed.draft;
  m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view});
  expect(m.detail().textContent).toContain("数量の記録有無を未取得");
  expect(m.detail().textContent).toContain("影響範囲不明の前提が1件");
  expect(m.detail().textContent).toContain("基準の対象一覧に含まれる: 保存時の対象");
  expect(m.detail().textContent).toContain("依存参照は未記録");
  expect(m.detail().textContent).toContain("作業基準は要見直し");
  const open=[...m.detail().querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent==="数量の出典を開く")!;
  expect(open.disabled).toBe(true);open.click();
  expect(m.messages.slice(base).filter(x=>x.cmd?.type==="estimate_document")).toHaveLength(0);
  view.session.strategy.confirmed.draft.basis.items=[{id:"aa",name:"同名でも別対象"}];
  m.click("再読込");m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view});
  expect(m.detail().textContent).toContain("基準の対象一覧には含まれていません");
  expect(m.messages.filter(x=>/update|submit/.test(x.cmd?.type??""))).toHaveLength(0);
});
function calculationFixture() {
  const m=quantityFixture();
  const evidence={note:"架空の入力",confidence:"assumed",sources:[{document_id:"pdf",page:2,region:null,drawing_no:null,note:null}]};
  const input={kind:"included",model:{width:{mm:10000,evidence},length:{mm:8000,evidence},thickness:{mm:120,evidence},deductions:[]}};
  const strategy={draft:{content:{summary:"架空の試算",work_order:["入力確認"],hold_policy:"未確認は保留"},source_revision:1,saved_revision:2,basis:{documents:[{id:"pdf",filename:"保存時.pdf"}],reading_status:"unrecorded",premises:[],premise_reviews:[],confirmations:[],items:[{id:"a",name:"同じ床"},{id:"aa",name:"同じ床"}]}},revision:3};
  const record={id:"01900000-0000-7000-8000-000000000035",item_id:"a",draft:{revision:1,saved_revision:4,target:{id:"a",name:"同じ床",unit:"m3"},input,strategy},result:null as any};
  const review={id:record.id,draft_changed:false,strategy_changed:false,upstream_changed:false,target_changed:false,missing_item_ids:[],invalid_sources:false,basis_unconfirmed:false};
  const show=(records:any[]=[],rev=3,id="older",reviews:any[]=records.map(()=>review))=>m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view:{sessions:[{id:"older",project_name:"採用案",revision:rev},{id:"newer",project_name:"別案",revision:3}],session:{id,project_name:id,revision:rev,documents:[{id:"pdf",filename:"現在.pdf"}],items:m.items,flags:[],premises:[],strategy:{draft:strategy.draft,confirmed:strategy},quantity_calculations:records,quantity_calculation_reviews:reviews},error:null,archived:true,versions:[{revision:3,updated_at:"",project_name:id},{revision:5,updated_at:"",project_name:id}],confirmation_state:{target:{project_id:"p",session_id:id},current:{revision:rev,head:null}}}});
  const fill=(label:string,value:string)=>{const f=m.doc.querySelector<HTMLInputElement>(`[aria-label="${label}"]`);expect(f,label).not.toBeNull();f!.value=value;f!.dispatchEvent(new m.win.Event("input",{bubbles:true}));};
  const result=(attempt:any,error:string|null)=>m.emit("gfp:quantity-calculation-saved",{...attempt,operation_id:attempt.request.operation_id,error,receipt:error?null:{target:attempt.request.target,current:{revision:4,head:null},applied:{revision:4,head:null},already_applied:false}});
  const button=(text:string)=>[...m.doc.querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent===text)!;
  m.click("再読込");show();return {...m,input,strategy,record,review,show,fill,result,button};
}

test("土間試算は対象別の入力を保持し、未保存・競合・遅延応答から数量へ採用しない",()=>{
  const m=calculationFixture();
  for(const[label,value]of [["幅 mm","10000"],["奥行 mm","8000"],["厚さ mm","120"],["幅の根拠","架空幅"],["奥行の根拠","架空奥行"],["厚さの根拠","架空厚さ"]])m.fill(label,value);
  m.click("試算入力を保存");const save=m.latest("quantity_calculation_update")!;
  expect(save.request.intent).toMatchObject({kind:"quantity_calculation.save",data:{item_id:"a",input:{kind:"included",model:{thickness:{mm:120}}}}});
  m.fill("厚さ mm","150");m.selectItem("aa");m.fill("幅 mm","2000");
  const read=m.latest("estimate_read");m.result(save,null);expect(m.latest("estimate_read")).not.toBe(read);
  m.show([{...m.record,id:save.request.intent.data.id}],4);
  expect(m.doc.querySelector<HTMLInputElement>('[aria-label="幅 mm"]')!.value).toBe("2000");
  m.selectItem("a");expect(m.doc.querySelector<HTMLInputElement>('[aria-label="厚さ mm"]')!.value).toBe("150");
  m.click("再読込");m.show([{...m.record,id:save.request.intent.data.id}],4);
  expect(m.button("保存済み入力で計算").disabled).toBe(true);
  m.click("試算入力を保存");const correction=m.latest("quantity_calculation_update")!;m.result(correction,"競合");
  m.click("試算の現在版を読み直す");m.show([m.record],4);m.click("試算の同じ操作を照合");const retry=m.latest("quantity_calculation_update")!;expect(retry.request).toEqual(correction.request);
  m.result(retry,"入力エラー");m.click("試算の現在版を読み直す");m.show([m.record],4);m.click("試算入力を保持して新しい操作を準備");
  expect(m.doc.querySelector<HTMLInputElement>('[aria-label="厚さ mm"]')!.value).toBe("150");
  expect(m.messages.some(x=>x.cmd?.request?.intent?.kind?.endsWith("adopt"))).toBe(false);
  expect(m.doc.body.textContent).toContain("試算候補・見積未反映");
});

test("土間試算の旧結果と保存入力・PDF版を分け、対象外や履歴で計算を開かない",()=>{
  const m=calculationFixture();
  const output={model:"rectangular_slab",rule_version:1,formula:"(W*L-sum(w*l))*T",exact_mm3:"9600000000",raw_m3:"9.6",candidate_m3:"9.600",rounding:"m3_half_up_3_decimals",deductions:[],check:{method:"remaining_cells_v1",exact_mm3:"9600000000",difference_mm3:"0",tolerance_mm3:"0"}};
  const record={...m.record,result:{id:m.record.id,revision:1,saved_revision:5,draft:m.record.draft,output}};
  m.click("再読込");m.show([record],5);m.click("保存済み入力で計算");expect(m.latest("quantity_calculation_update")!.request.intent).toEqual({kind:"quantity_calculation.calculate",reason:"保存済み入力から試算候補を計算",data:{id:record.id,draft_revision:1}});
  m.result(m.latest("quantity_calculation_update")!,null);m.show([{...record,draft:{...record.draft,revision:2,input:{kind:"excluded",reason:"対象外を検討"}}}],6,"older",[{...m.review,draft_changed:true}]);
  const panel=m.doc.querySelector('[aria-label="土間の試算候補"]')!;expect(panel.textContent).toContain("旧入力の結果");expect(panel.textContent).toContain("9.600");expect(panel.textContent).toContain("対象外を検討");expect(panel.textContent).toContain("図面読取・設計適用の独立検証は未実施");
  expect(m.button("保存済み入力で計算").disabled).toBe(true);
  expect(panel.querySelector('[role="status"]')!.textContent).not.toContain("見積は未反映");
  panel.querySelector<HTMLButtonElement>('[data-calculation-source]')!.click();expect(m.latest("estimate_document")).toMatchObject({revision:4,original:"adopted",document_id:"pdf",page:2});
  const versions=m.doc.querySelector<HTMLSelectElement>('[aria-label="表示する版"]')!;versions.value="5";versions.dispatchEvent(new m.win.Event("change",{bubbles:true}));m.show([record],5);
  expect(m.doc.querySelector('[aria-label="幅 mm"]')).toBeNull();expect(panel.textContent).toContain("閲覧専用");
});

test("土間試算の出典・控除を入力し、空寸法と理由なし対象外は保存しない",()=>{
  const m=calculationFixture();m.click("再読込");m.show([m.record],4);
  m.fill("幅 mm","");expect(m.button("試算入力を保存").disabled).toBe(true);m.fill("幅 mm","10000");
  m.click("全厚控除を追加");m.fill("控除1の名前","開口A");m.fill("控除1の幅","2000");m.fill("控除1の奥行","3000");m.fill("控除1の根拠","架空の開口");
  const counterpart=m.doc.querySelector<HTMLSelectElement>('[aria-label="控除1の相手"]')!;counterpart.value="aa";counterpart.dispatchEvent(new m.win.Event("change",{bubbles:true}));
  m.click("控除1の出典を追加");m.fill("控除1の出典ページ1","3");
  m.click("試算入力を保存");const save=m.latest("quantity_calculation_update")!;
  expect(save.request.intent.data.input.model.deductions).toEqual([{id:"開口A",counterpart_item_id:"aa",x_mm:0,y_mm:0,width_mm:2000,length_mm:3000,evidence:{note:"架空の開口",confidence:"assumed",sources:[{document_id:"pdf",page:3,region:null,drawing_no:null,note:null}]}}]);
  expect(save.request.intent.data.input.model.width.evidence.sources[0].page).toBe(2);
  m.result(save,null);m.show([{...m.record,draft:{...m.record.draft,input:save.request.intent.data.input}}],5);
  const kind=m.doc.querySelector<HTMLSelectElement>('[aria-label="試算の対象区分"]')!;kind.value="excluded";kind.dispatchEvent(new m.win.Event("change",{bubbles:true}));
  expect(m.button("試算入力を保存").disabled).toBe(true);m.fill("試算の対象外理由","施工範囲外の仮条件");m.click("試算入力を保存");expect(m.latest("quantity_calculation_update")!.request.intent.data.input).toEqual({kind:"excluded",reason:"施工範囲外の仮条件"});
});

test("土間試算は別対象にいる間の保存成功でも案を更新し、戻った対象の保存入力を表示する",()=>{
  const m=calculationFixture();
  for(const[label,value]of [["幅 mm","10000"],["奥行 mm","8000"],["厚さ mm","120"],["幅の根拠","架空幅"],["奥行の根拠","架空奥行"],["厚さの根拠","架空厚さ"]])m.fill(label,value);
  m.click("試算入力を保存");const save=m.latest("quantity_calculation_update")!;m.selectItem("aa");m.fill("幅 mm","2345");const oldRead=m.latest("estimate_read")!;
  m.result(save,null);expect(m.latest("estimate_read")!.request_id).not.toBe(oldRead.request_id);
  m.show([{...m.record,id:save.request.intent.data.id,draft:{...m.record.draft,input:save.request.intent.data.input}}],4);
  expect(m.doc.querySelector<HTMLInputElement>('[aria-label="幅 mm"]')!.value).toBe("2345");
  m.selectItem("a");expect(m.doc.querySelector<HTMLInputElement>('[aria-label="厚さ mm"]')!.value).toBe("120");expect(m.button("保存済み入力で計算").disabled).toBe(false);
});
function costingFixture() {
 const m=calculationFixture();
 const basis={kind:"manual",confidence:"assumed",source:"架空単価",version:"v1",region:"",scope:"材料のみ"};
 const price={unit_price:100,base_price:0,basis};
 const costing={id:"01900000-0000-7000-8000-000000000036",draft:{revision:1,saved_revision:4,content:{calculation_id:m.record.id,nodes:[{item_id:"a",scope:"材料のみ",method:{kind:"material"},price}],unrelated:[{item_id:"aa",reason:"別範囲"}]}},adopted:null};
 const show=(rev=4,id="older",model:any=costing)=>m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view:{sessions:[{id:"older",project_name:"採用案",revision:rev},{id:"newer",project_name:"別案",revision:3}],session:{id,project_name:id,revision:rev,documents:[],items:m.items,flags:[],quantity_calculations:[m.record],costing:model,costing_review:{adopted:false,needs_review:false,can_adopt:true,problems:[]}},error:null,archived:true,versions:[{revision:3},{revision:4}],confirmation_state:{target:{project_id:"p",session_id:id},current:{revision:rev,head:null}}}});
 m.click("再読込");show();
 const row={quantity:9.6,quantity_decimal:"9.600",unit_price:100,base_price:0,price_basis:basis,amount:960};
 const preview={session_revision:4,draft_revision:1,result_id:m.record.id,result_revision:1,correction:null,rows:[{item_id:"a",before:{...row,quantity:1,quantity_decimal:null,amount:100},after:row}],before_total:100,after_total:960,difference:860,digest:"server-digest"};
 const respond=(attempt:any,p=preview)=>m.emit("gfp:costing-preview",{...attempt,error:null,state:{target:{project_id:"p",session_id:"older"},current:{revision:4,head:null},preview:p}});
 return {...m,show,costing,preview,respond};
}
test("採用は差分確認を要し、古い差分を失効させ、同じ操作を照合する",()=>{
 const m=costingFixture();
 expect(m.doc.querySelector('[aria-label="数量と関連費用の採用"]')).not.toBeNull();
 expect(m.button("この差分を採用")).toBeUndefined();
 m.click("採用差分を確認");const first=m.latest("costing_preview")!;expect(first.session_id).toBe("older");m.respond(first);
 expect(m.doc.querySelector('[aria-label="採用差分"]')!.textContent).toContain("960");
 m.click("再読込");m.show(5);expect(m.button("この差分を採用")).toBeUndefined();
 m.respond(first);expect(m.button("この差分を採用")).toBeUndefined();
 m.click("再読込");m.show();m.click("採用差分を確認");m.respond(m.latest("costing_preview")!);m.click("この差分を採用");
 const commit=m.latest("costing_update")!;expect(commit.request.intent).toMatchObject({kind:"costing.adopt",data:{preview_digest:"server-digest",draft_revision:1,result_revision:1}});
 expect(commit.request.intent.data.rows).toBeUndefined();
 m.emit("gfp:costing-saved",{...commit,operation_id:commit.request.operation_id,error:"結果不明"});m.click("採用の同じ操作を照合");expect(m.latest("costing_update")!.request).toEqual(commit.request);
});
test("分類は明示し、案を切り替えても未保存入力を保持する",()=>{
 const m=costingFixture();m.click("再読込");m.show(4,"older",null);
 const select=m.doc.querySelector<HTMLSelectElement>('[aria-label="aの費用分類"]')!;expect(select.value).toBe("");
 select.value="unrelated";select.dispatchEvent(new m.win.Event("change",{bubbles:true}));m.fill("aの非連動理由","別範囲");
 m.select("newer");m.show(4,"newer",null);m.select("older");m.show(4,"older",null);
 expect(m.doc.querySelector<HTMLInputElement>('[aria-label="aの非連動理由"]')!.value).toBe("別範囲");
});

test("価格訂正は数量入力を送らず根拠を保持し、採用版のPDFと履歴は閲覧専用",()=>{
 const m=costingFixture();const adopted={...m.costing,adopted:{id:"adopt",revision:1,saved_revision:4,draft:m.costing.draft,result:{id:m.record.id,revision:1,saved_revision:4,draft:m.record.draft,output:{}},preview:m.preview}};
 m.click("再読込");m.show(4,"older",adopted);
 const select=m.doc.querySelector<HTMLSelectElement>('[aria-label="価格訂正の対象"]')!;select.value="a";select.dispatchEvent(new m.win.Event("change",{bubbles:true}));
 m.fill("価格訂正の単価","120");m.fill("価格訂正の根拠版","回答2");m.click("価格訂正の差分を確認");const attempt=m.latest("costing_preview")!;
 expect(attempt.correction).toMatchObject({item_id:"a",price:{unit_price:120,basis:{source:"架空単価",version:"回答2"}}});
 expect(attempt.input).toBeUndefined();m.respond(attempt,{...m.preview,correction:attempt.correction});m.click("この差分を採用");expect(m.latest("costing_update")!.request.intent.kind).toBe("costing.reprice");
 const button=m.doc.querySelector<HTMLButtonElement>('[aria-label="数量と関連費用の採用"] [data-calculation-source]')!;button.click();expect(m.latest("estimate_document")).toMatchObject({revision:4,original:"adopted",page:2});
 const revision=m.doc.querySelector<HTMLSelectElement>('[aria-label="表示する版"]')!;revision.value="3";revision.dispatchEvent(new m.win.Event("change",{bubbles:true}));m.show(3,"older",adopted);
 expect(m.button("採用差分を確認")).toBeUndefined();expect(m.doc.querySelector('[aria-label="価格訂正の対象"]')).toBeNull();
});

test("費用モデルは選んだ分類と入力した根拠だけを保存し、未分類を推定しない",()=>{
 const m=costingFixture();m.click("再読込");m.show(4,"older",null);
 const choose=(label:string,value:string)=>{const el=m.doc.querySelector<HTMLSelectElement>(`[aria-label="${label}"]`)!;el.value=value;el.dispatchEvent(new m.win.Event("change",{bubbles:true}));};
 choose("採用する土間計算",m.record.id);choose("aの費用分類","material");
 for(const [label,value] of [["aの単価","100"],["aの基本料","0"],["aの包含範囲","材料のみ"],["aの単価根拠","架空価格表"],["aの根拠版","回答1"]])m.fill(label,value);
 m.click("費用モデルを保存");const save=m.latest("costing_update")!;
 expect(save.request.intent.kind).toBe("costing.save");expect(save.request.intent.data.content.nodes).toHaveLength(1);expect(save.request.intent.data.content.unrelated).toEqual([]);
 expect(save.request.intent.data.content.nodes[0]).toMatchObject({item_id:"a",scope:"材料のみ",method:{kind:"material"},price:{unit_price:100,basis:{source:"架空価格表",version:"回答1"}}});
 expect(m.doc.querySelector<HTMLSelectElement>('[aria-label="aの費用分類"]')!.closest('fieldset')!.parentElement!.closest('fieldset')!.hasAttribute('disabled')).toBe(true);
});

test("計算も採用も未記録の対象を採用済みと表示しない",()=>{
 const m=calculationFixture();const panel=m.doc.querySelector('[aria-label="土間の試算候補"]')!;
 expect(panel.textContent).toContain("試算候補・見積未反映");expect(panel.textContent).not.toContain("採用済みの数量結果あり");
});

function reviewFixture(){
 const m=mount();m.choosePackage("estimate-v2");m.reply(m.latest("estimate_read")!,null);m.select("older");
 const item={id:"slab",name:"土間",category:"土間",spec:"",quantity:9.6,unit:"m3",unit_price:100,base_price:null,amount:960,note:"仮条件",confidence:"assumed",quantity_confidence:"assumed",price_basis:null,source:"manual",sources:[]};
 const target={project_id:"p",session_id:"older"},current={revision:9,head:null};
 const summary={revision:9,total:960,rows:[{item,amount:960,quantity_status:"adopted",quantity_basis:"9.600 m³ / 入力保存版4",inclusion:"材料のみ"}],documents:[],issues:[{kind:"unanswered",id:"q",item_ids:["slab"],message:"強度の設計回答待ち"}]};
 const source={revision:9,sha256:"c".repeat(64),size:123};
 const input={name:"確認A",reviewer:"担当",scope:"土間のみ",comment:"条件付き",acknowledged_unresolved:true};
 const version={id:"01900000-0000-7000-8000-000000000038",input,created_at:"2026-11-07T00:00:00Z",recorded_revision:8,source:{revision:7,sha256:"a".repeat(64),size:111},summary:{...summary,revision:7}};
 const show=(revision=9,id="older")=>m.emit("gfp:estimate-workspace",{...m.latest("estimate_read"),view:{sessions:[{id:"older",project_name:"採用案",revision},{id:"newer",project_name:"別案",revision:2}],session:{id,project_name:id,revision,items:[item],documents:[],flags:[]},error:null,archived:true,versions:[{revision:7},{revision:9}],confirmation_state:{target:{...target,session_id:id},current:{revision,head:null}}}});
 show();m.click("見積確認");
 const state={target,current,summary,versions:[version],history:[{source,total:960},{source:version.source,total:960}]};
 const respond=(request:any,data:any)=>m.emit("gfp:review-read",{...request,state:data,error:null});
 respond(m.latest("review_read")!,state);
 const fill=(label:string,value:string)=>{const el=m.doc.querySelector<HTMLInputElement|HTMLTextAreaElement>(`[aria-label="${label}"]`);expect(el,label).not.toBeNull();el!.value=value;el!.dispatchEvent(new m.win.Event("input",{bubbles:true}));};
 const button=(text:string)=>[...m.doc.querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent===text);
 return {...m,item,target,current,summary,source,input,version,state,show,respond,fill,button};
}
test("確認版は未解決事項を承知してプレビュー後にだけ保存し、応答不明は同じ操作を照合する",()=>{
 const m=reviewFixture();expect(m.doc.querySelector('[aria-label="条件付き確認版"]')).not.toBeNull();
 expect(m.doc.querySelector('[aria-label="条件付き確認版"]')!.textContent).toContain("強度の設計回答待ち");
 expect(m.button("確認版の保存前に確認")!.disabled).toBe(true);
 m.fill("確認版の名前","確認A");m.fill("確認者の入力記録","担当");m.fill("確認した範囲","土間のみ");m.fill("確認コメント","条件付き");
 const ack=m.doc.querySelector<HTMLInputElement>('[aria-label="未解決事項を承知"]')!;ack.click();m.click("確認版の保存前に確認");
 const preview=m.latest("review_read")!;expect(preview.query).toEqual({kind:"preview",input:m.input});expect(m.latest("review_update")).toBeUndefined();
 m.respond(preview,{target:m.target,current:m.current,source:m.source,input:m.input,summary:m.summary,digest:"review-digest"});
 m.click("この内容で確認版を記録");const write=m.latest("review_update")!;
 expect(write.request.intent).toMatchObject({kind:"review.create",data:{input:m.input,preview_digest:"review-digest"}});
 expect(write.request.intent.data.items).toBeUndefined();
 m.emit("gfp:review-saved",{...write,operation_id:write.request.operation_id,error:"結果不明"});m.click("確認版の同じ操作を照合");expect(m.latest("review_update")!.request).toEqual(write.request);
});
test("確認版の遅延返信を別案へ混ぜず、案別の確認入力を保持する",()=>{
 const m=reviewFixture();m.fill("確認版の名前","入力を保持");
 const select=m.doc.querySelector<HTMLSelectElement>('[aria-label="確認版を選択"]')!;select.value=m.version.id;select.dispatchEvent(new m.win.Event("change",{bubbles:true}));const old=m.latest("review_read")!;
 m.select("newer");m.show(2,"newer");m.respond(old,{target:m.target,current:m.current,version:m.version,session:{}});
 expect(m.latest("estimate_read")!.session_id).toBe("newer");expect(m.latest("estimate_read")!.revision).toBeNull();
 m.select("older");m.show();expect(m.doc.querySelector<HTMLInputElement>('[aria-label="確認版の名前"]')!.value).toBe("入力を保持");
});
test("選択した確認版のCSVとPDFは元版へ固定し、閲覧中は保存・復元を実行できない",()=>{
 const m=reviewFixture();m.version.summary.documents=[{id:"pdf",filename:"当時の図面.pdf",sha256:"b".repeat(64),size:42,source_path:"x.pdf"}] as any;
 const select=m.doc.querySelector<HTMLSelectElement>('[aria-label="確認版を選択"]')!;select.value=m.version.id;select.dispatchEvent(new m.win.Event("change",{bubbles:true}));
 m.respond(m.latest("review_read")!,{target:m.target,current:m.current,version:m.version,session:{}});
 expect(m.latest("estimate_read")!.revision).toBe(7);m.show(7);
 expect(m.doc.querySelector('[aria-label="確認版の閲覧"]')!.textContent).toContain("確認A");
 expect(m.button("確認版の保存前に確認")).toBeUndefined();expect(m.button("この差分で新しい版を作る")).toBeUndefined();
 m.click("この確認版をCSVへ出力");expect(m.latest("review_export")).toMatchObject({session_id:"older",version_id:m.version.id});
 m.doc.querySelector<HTMLButtonElement>('[data-review-document="pdf"]')!.click();expect(m.latest("estimate_document")).toMatchObject({revision:7,original:"adopted",document_id:"pdf"});
});

test("復元は差分・保持対象・理由を確認し、欠けた保存返信で成功表示しない",()=>{
 const m=reviewFixture();const source=m.version.source;
 const select=m.doc.querySelector<HTMLSelectElement>('[aria-label="復元元の保存版"]')!;select.value=JSON.stringify(source);select.dispatchEvent(new m.win.Event("change",{bubbles:true}));m.fill("復元する理由","数量をAへ戻す");
 m.click("復元する差分を確認");const read=m.latest("review_read")!;expect(read.query).toEqual({kind:"restore_preview",source});
 m.respond(read,{target:m.target,current:m.current,source,before:m.summary,after:{...m.summary,revision:10,total:900},difference:-60,restored_fields:["数量・価格・資料"],retained_fields:["現在の未回答を保持"],changed_fields:["数量"],digest:"restore-digest"});
 const panel=m.doc.querySelector('[aria-label="復元差分"]')!;expect(panel.textContent).toContain("現在の未回答を保持");expect(panel.textContent).toContain("数量をAへ戻す");
 m.click("この差分で新しい版を作る");const write=m.latest("review_update")!;expect(write.request.intent).toMatchObject({kind:"review.restore",reason:"数量をAへ戻す",data:{source,preview_digest:"restore-digest"}});
 m.emit("gfp:review-saved",{...write,operation_id:write.request.operation_id,error:null,receipt:{target:m.target}});
 expect(m.doc.querySelector('[aria-label="条件付き確認版"]')!.textContent).not.toContain("新しい版として復元しました");
 expect(m.button("確認版の同じ操作を照合")).toBeDefined();
});
test("確認版の競合後は現在状態を読み直して入力を保った新しい操作を準備できる",()=>{
 const m=reviewFixture();for(const [label,value] of [["確認版の名前","競合後の下書き"],["確認者の入力記録","担当"],["確認した範囲","土間のみ"]])m.fill(label,value);
 m.doc.querySelector<HTMLInputElement>('[aria-label="未解決事項を承知"]')!.click();m.click("確認版の保存前に確認");let p=m.latest("review_read")!;
 m.respond(p,{target:m.target,current:m.current,source:m.source,input:p.query.input,summary:m.summary,digest:"digest"});m.click("この内容で確認版を記録");const write=m.latest("review_update")!;
 m.emit("gfp:review-saved",{...write,operation_id:write.request.operation_id,error:"版が変わりました"});
 m.click("確認版の現在状態を読み直す");p=m.latest("review_read")!;m.respond(p,m.state);
 m.click("入力を保持して新しい確認操作を準備");m.show();m.respond(m.latest("review_read")!,m.state);
 expect(m.doc.querySelector<HTMLInputElement>('[aria-label="確認版の名前"]')!.value).toBe("競合後の下書き");expect(m.button("確認版の保存前に確認")!.disabled).toBe(false);
 expect(m.latest("review_update")!.request.operation_id).toBe(write.request.operation_id);
});

test("復元元の選択は一覧再読込でも表示と一致し、復元成功後は選び直す",()=>{
 const m=reviewFixture();const source=m.version.source;
 const select=m.doc.querySelector<HTMLSelectElement>('[aria-label="復元元の保存版"]')!;
 select.value=JSON.stringify(source);select.dispatchEvent(new m.win.Event("change",{bubbles:true}));m.fill("復元する理由","数量をAへ戻す");
 m.click("確認版一覧を読み直す");m.respond(m.latest("review_read")!,JSON.parse(JSON.stringify(m.state)));
 expect(select.value).toBe(JSON.stringify(source));
 expect(select.selectedOptions[0]?.textContent).toContain("版7");
 m.click("復元する差分を確認");const read=m.latest("review_read")!;
 expect(read.query.source).toEqual(source);
 m.respond(read,{target:m.target,current:m.current,source,before:m.summary,after:{...m.summary,revision:10,total:900},difference:-60,restored_fields:["数量"],retained_fields:["現在の未回答"],changed_fields:["数量"],digest:"restore-digest"});
 m.click("この差分で新しい版を作る");const write=m.latest("review_update")!;
 m.emit("gfp:review-saved",{...write,operation_id:write.request.operation_id,error:null,receipt:{target:m.target,applied:{revision:10},current:{revision:10}}});
 expect(select.value).toBe("");expect(m.button("復元する差分を確認")!.disabled).toBe(true);
});

test("案件ホームの一貫フローから最新積算案・成果品画面へ直接遷移でき、積算の空状態カード・STEP別相談・金額算定での費用モデル表示が動く", () => {
  const m = mount();
  const wfLoad = m.latest("workflow")!;
  m.emit("gfp:workflow", {
    project_id: "case-a",
    request_id: wfLoad.request_id,
    data: { ledger: { version: 1, revision: 1, tasks: [] }, gfp_dir: "/case/GFP", box_source: null },
    error: null,
  });
  m.emit("gfp:phases", {
    project_id: "case-a",
    facts: {
      sources: { snapshots: 1, files: 3, sheets: 2, received_at: "2026-11-24T00:00:00Z", label: "初回", confidence: "confirmed" },
      sessions: [{ id: "older", project_name: "採用案", revision: 3, item_count: 10, pending_confirmations: 1, document_count: 2, snapshot_id: "s1", updated_at: "2026-11-24T01:00:00Z" }],
      deliveries: [{ session_id: "older", path: "GFP/estimate/out.csv", revision: 3, snapshot_id: "s1", delivered_at: "2026-11-24T02:00:00Z", size: 256 }],
    },
  });
  const dashboard = m.doc.querySelector('[aria-label="案件の一貫フロー"]');
  expect(dashboard).not.toBeNull();
  expect(dashboard!.textContent).toContain("採用案");
  m.click("積算案「採用案」（版3）を開く");
  expect(m.latest("screen_changed")).toMatchObject({ screen: "estimate-v2", estimate_session_id: "older" });

  // 案を未選択に戻したとき、中央の空状態からワンクリックで案カード選択または初手作成相談ができる
  m.select("");
  m.reply(m.latest("estimate_read")!, null);
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  m.click("資料から積算案を作る（チャットで頼む）");
  expect(composer.value).toContain("積算案を作成");
  composer.value = "";
  composer.dispatchEvent(new m.win.Event("input", { bubbles: true }));

  const pickCard = m.doc.querySelector<HTMLButtonElement>('[data-session-pick="older"]');
  expect(pickCard).not.toBeNull();
  pickCard!.click();
  expect(m.latest("estimate_read")).toMatchObject({ session_id: "older" });
  m.reply(m.latest("estimate_read")!, "older");

  // STEP 5（金額算定）でも「数量と関連費用の採用」（Costing）が表示され、STEP別の相談ボタンが動く
  m.click("金額算定");
  expect(m.doc.querySelector('[aria-label="数量と関連費用の採用"]')).not.toBeNull();
  m.click("単価と単価根拠・包含範囲を整理する（チャットで頼む）");
  expect(composer.value).toContain("単価根拠");

  // STEP 6（見積確認）から成果品・納品画面へ直接遷移できる
  m.click("見積確認");
  m.click("成果品・納品を開く");
  expect(m.latest("screen_changed")).toMatchObject({ screen: "delivery" });
});

test("確認事項ドロワーは資料確認・前提整理で開き、方針まとめ以降のSTEPでは主コンテンツの下で自動折りたたみつつ下書きを保持する", () => {
  const m = mount();
  m.choosePackage("estimate-v2");
  m.reply(m.latest("estimate_read")!, null);
  m.select("older");
  m.emit("gfp:estimate-workspace", {
    ...m.latest("estimate_read")!,
    view: {
      sessions: [{ id: "older", project_name: "採用案", revision: 3 }],
      session: { id: "older", project_name: "採用案", revision: 3, documents: [], items: [], flags: [], confirmations: [] },
      error: null,
      confirmation_state: { target: { project_id: "case-a", session_id: "older" }, current: { revision: 3, head: null } },
    },
  });

  const drawer = () => m.doc.querySelector<HTMLDetailsElement>("details.estimate-confirmations-drawer")!;
  expect(drawer()).not.toBeNull();
  expect(drawer().open).toBe(true);

  m.doc.querySelector<HTMLElement>(".estimate-confirmation-editor summary")!.click();
  const field = m.doc.querySelector<HTMLTextAreaElement>('[aria-label="確認したい内容"]')!;
  field.value = "STEP移動中も保持する確認下書き";
  field.dispatchEvent(new m.win.Event("input", { bubbles: true }));

  m.click("数量拾い");
  expect(drawer().open).toBe(false);
  expect(m.doc.querySelector<HTMLTextAreaElement>('[aria-label="確認したい内容"]')!.value).toBe("STEP移動中も保持する確認下書き");

  m.click("前提整理");
  expect(drawer().open).toBe(true);
  expect(m.doc.querySelector<HTMLTextAreaElement>('[aria-label="確認したい内容"]')!.value).toBe("STEP移動中も保持する確認下書き");
});

test("積算案の状況サマリ・数量拾いからのCAD数量連携と相互遷移・数量と金額の要確認明細絞り込みが動く", () => {
  const m = mount({ last_screen: "estimate-v2", estimate_step: "quantities", estimate_session_id: "older", companion_open: true, companion_side: "right" });
  m.emit("gfp:estimate-workspace", {
    ...m.latest("estimate_read")!,
    view: {
      sessions: [{ id: "older", project_name: "採用案", revision: 3 }],
      session: {
        id: "older",
        project_name: "採用案",
        revision: 3,
        updated_at: "",
        snapshot_id: null,
        documents: [{ id: "d1", filename: "平面図.pdf", is_primary: true, sha256: null, source_path: "平面図.pdf" }],
        flags: [],
        confirmations: [
          { id: "c1", question: "天井高の確認", evidence: "図面未記載", item_ids: ["item-pending"], answer: null },
          { id: "c2", question: "巾木の仕様", evidence: "仕上表", item_ids: ["item-ok"], answer: { text: "ソフト巾木 H=60", status: "recorded" } },
        ],
        items: [
          {
            id: "item-ok",
            name: "ソフト巾木",
            category: "内装",
            spec: "H=60",
            quantity: 24,
            unit: "m",
            unit_price: 900,
            base_price: null,
            amount: 21600,
            note: "展開図より",
            confidence: "confirmed",
            quantity_confidence: "confirmed",
            price_basis: { confidence: "confirmed", source: "単価DB", version: "2026", region: "東京", scope: "材工共" },
            source: "unit_price_db",
            sources: [{ document_id: "d1", page: 1, drawing_no: "A-01", region: null, note: null }],
            quantity_evidence: { value: 24, unit: "m", confidence: "confirmed", legacy_confidence: null },
          },
          {
            id: "item-pending",
            name: "ビニルクロス",
            category: "内装",
            spec: "量産品",
            quantity: 34.2,
            unit: "m2",
            unit_price: 1400,
            base_price: null,
            amount: 47880,
            note: "天井高は仮置き",
            confidence: "assumed",
            quantity_confidence: "assumed",
            price_basis: { confidence: "confirmed", source: "単価DB", version: "2026", region: "東京", scope: "材工共" },
            source: "claude",
            sources: [],
            quantity_evidence: { value: 34.2, unit: "m2", confidence: "assumed", legacy_confidence: null },
          },
        ],
      },
      error: null,
    },
  });

  // 1. コンテキストバーに合計金額・確度内訳・未解決の確認事項件数が表示される
  const ctx = m.doc.querySelector('[aria-label="積算案の状況"]')!;
  expect(ctx).not.toBeNull();
  expect(ctx.textContent).toContain("確定 1 / 要確定 1");
  expect(ctx.textContent).toContain("保存合計 69,480 円");
  expect(ctx.textContent).toContain("未解決の確認事項 1 件");

  // 2. 数量拾い STEP の要確認・未確定フィルター
  const qtyTargets = () => [...m.doc.querySelectorAll(".quantity-targets li")].map(li => li.textContent);
  expect(qtyTargets()).toHaveLength(2);
  m.click("要確認・未確定のみ (1)");
  expect(qtyTargets()).toHaveLength(1);
  expect(qtyTargets()[0]).toContain("ビニルクロス");
  m.click("すべて (2)");
  expect(qtyTargets()).toHaveLength(2);

  // 3. 数量拾い STEP から CAD の数量取り込み・照合をチャットに頼める
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  m.click("CAD の数量を取り込む・照合（チャットで頼む）");
  expect(composer.value).toContain("plan_quantities");
  expect(composer.value).toContain("GetSession");
  composer.value = "";
  composer.dispatchEvent(new m.win.Event("input", { bubbles: true }));

  // 4. 金額算定 STEP の要確認・未確定フィルター
  m.click("金額算定");
  const pricingGroup = m.doc.querySelector('[aria-label="金額明細の絞り込み"]')!;
  const pricingRows = () => [...m.doc.querySelectorAll(".estimate-workspace-table tbody tr")].map(tr => tr.textContent);
  expect(pricingRows()).toHaveLength(2);
  [...pricingGroup.querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent?.includes("要確認・未確定のみ"))!.click();
  expect(pricingRows()).toHaveLength(1);
  expect(pricingRows()[0]).toContain("ビニルクロス");
  [...pricingGroup.querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent?.includes("すべて"))!.click();
  expect(pricingRows()).toHaveLength(2);

  // 5. 数量拾い STEP から CAD の数量 STEP へ直接遷移できる
  m.click("数量拾い");
  m.click("CAD の数量STEPを開く");
  expect(m.latest("screen_changed")).toMatchObject({ screen: "cad", cad_step: "quantities" });
});
