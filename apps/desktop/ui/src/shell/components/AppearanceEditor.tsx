import { createEffect, createMemo, createSignal, onCleanup, Show } from "solid-js";
import { EditorHostProvider } from "@chronista-club/creo-ui-editor-host";
import { applyTheme, DEFAULT_THEME, THEMES } from "../../shared/theme";
import { requestId } from "../../integrations/agent-chat/ai-settings";
import { acceptsAppearanceValue, appearanceHostConfig, useAppearanceFields } from "../appearance-fields";
import { postAppearanceWindow, type AppearanceAction, type AppearanceView, type Values } from "../appearance-window";

type Entry = { saved: Values; draft: Values; loaded: boolean; pending: {id: string; kind: "get" | "save"; values?: Values} | null; error: string | null };
const empty = (): Entry => ({saved:{},draft:{},loaded:false,pending:null,error:null});

/** 本体が外観の正本を持ち、操作窓へsnapshotを送る。App/Chatはremountしない。 */
export default function AppearanceEditor(props: {theme: string; themeSaving: boolean; themeError: string | null; onTheme: (id: string) => void; ready?: boolean; onPresetTheme: (id:string) => void; open: boolean; onOpen: () => void; onClose: () => void}) {
  const [preset,setPreset] = createSignal("fuji");
  const [presets,setPresets] = createSignal<Record<string,string>>({});
  const [catalogLoaded,setCatalogLoaded] = createSignal(false);
  const [catalogMessage,setCatalogMessage] = createSignal<string|null>(null);
  const [catalogError,setCatalogError] = createSignal<string|null>(null);
  const [catalogPending,setCatalogPending] = createSignal<{id:string;kind:"list"|"create"|"select"|"overwrite";name?:string;theme:string;values?:Values}|null>(null);
  const draftThemes = new Map<string,string>();
  const [entries,setEntries] = createSignal<Record<string,Entry>>({});
  const [ack,setAck] = createSignal<AppearanceView["ack"]>(null);
  const [windowError,setWindowError] = createSignal<string | null>(null);
  const theme = createMemo(() => THEMES.some(item => item.id === props.theme) ? props.theme : DEFAULT_THEME);
  let epoch = 0;
  let version = 0;
  const context = createMemo(() => ({theme:theme(),preset:preset(),epoch:++epoch}));
  const key = (name:string,id:string) => `${name}:${id}`;
  const entry = (id: string) => entries()[id] ?? empty();
  const update = (id: string, change: (value: Entry) => Entry) => setEntries(all => ({...all,[id]:change(all[id] ?? empty())}));
  const timers = new Map<string,ReturnType<typeof setTimeout>>();
  const request = (name:string, id: string, kind: "get" | "save") => {
    const entryKey = key(name,id);
    const before = entry(entryKey);
    if (before.pending || (kind === "save" && !before.loaded)) return;
    const request_id = requestId();
    const values = kind === "save" ? {...before.draft} : undefined;
    update(entryKey,value => ({...value,pending:{id:request_id,kind,values},error:null}));
    timers.set(request_id,setTimeout(() => {
      timers.delete(request_id);
      update(entryKey,value => value.pending?.id !== request_id ? value : {...value,pending:null,error: kind === "save" ? "保存結果を確認できませんでした。再読込で確認してください。" : "外観を読み込めませんでした。再試行してください。"});
    },10_000));
    window.ipc?.postMessage(JSON.stringify({kind:"appearance",cmd:{type:kind,preset:name,theme:id,request_id,...(values ? {values} : {})}}));
  };
  const requestCatalog = (kind:"list"|"create"|"select"|"overwrite", name?:string) => {
    if (catalogPending()) return;
    const current = entry(key(preset(),theme()));
    if (kind !== "list" && (!catalogLoaded() || !current.loaded || current.pending?.kind === "get")) return;
    if (kind === "create" && (!name || !/^[a-z0-9_-]{1,48}$/.test(name) || Object.hasOwn(presets(),name))) {
      setCatalogError("名前は半角英小文字・数字・ハイフン・アンダースコアで1〜48文字。既存と異なる名前を付けてください。"); return;
    }
    if (kind === "select" && (!name || !Object.hasOwn(presets(),name))) return;
    if (catalogLoaded()) draftThemes.set(preset(),theme());
    const pending = {id:requestId(),kind,name,theme:theme(),values:kind === "create" || kind === "overwrite" ? {...current.draft} : undefined};
    setCatalogPending(pending); setCatalogError(null); setCatalogMessage(null);
    timers.set(pending.id,setTimeout(() => {
      timers.delete(pending.id);
      if (catalogPending()?.id !== pending.id) return;
      setCatalogPending(null); setCatalogError("外観一覧の処理結果を確認できませんでした。一覧を再読込してください。");
    },10_000));
    window.ipc?.postMessage(JSON.stringify({kind:"appearance",cmd:{type:kind === "overwrite" ? "save" : kind,theme:pending.theme,preset:name,request_id:pending.id,...(pending.values ? {values:pending.values} : {})}}));
  };
  createEffect(() => props.ready !== false && !catalogLoaded() && !catalogPending() && !catalogError(), shouldRequest => {
    if (shouldRequest) requestCatalog("list");
  });
  const receive = (event: Event) => {
    const reply = (event as CustomEvent<{theme:string;preset:string;request_id:string;values?:Values;presets?:Record<string,string>;selected?:string;error?:string|null}>).detail;
    if (!reply) return;
    const pending = catalogPending();
    if (pending?.id === reply.request_id) {
      clearTimeout(timers.get(reply.request_id)); timers.delete(reply.request_id);
      setCatalogPending(null);
      if (reply.error || !reply.presets || !reply.selected || !reply.presets[reply.selected]) {
        setCatalogError(reply.error || "外観一覧の応答を読めませんでした。"); return;
      }
      const initial = !catalogLoaded();
      setPresets(reply.presets); setCatalogLoaded(true); setCatalogError(null);
      if (pending.kind === "overwrite") {
        setCatalogMessage("defaultに現在の外観を保存しました");
        draftThemes.set(pending.name!,pending.theme);
        update(key(pending.name!,pending.theme),value => {
          const dirty = [...new Set([...Object.keys(value.draft),...Object.keys(value.saved)])].some(key => value.draft[key] !== value.saved[key]);
          return {...value,saved:{...pending.values!},draft:dirty ? value.draft : {...pending.values!},loaded:true,error:null};
        });
        return;
      }
      const selected = reply.selected;
      if (pending.kind === "create") {
        update(key(selected,pending.theme),() => ({saved:{...pending.values!},draft:{...pending.values!},loaded:true,pending:null,error:null}));
        draftThemes.set(selected,pending.theme);
      }
      const changed = selected !== preset();
      setPreset(selected);
      if (!initial && (pending.kind !== "list" || changed)) props.onPresetTheme(draftThemes.get(selected) ?? reply.presets[selected]);
      return;
    }
    const entryKey = key(reply.preset,reply.theme);
    const before = entry(entryKey);
    if (before.pending?.id !== reply.request_id) return;
    clearTimeout(timers.get(reply.request_id));
    timers.delete(reply.request_id);
    if (reply.error || !reply.values) {
      update(entryKey,value => ({...value,pending:null,error:reply.error || "外観の応答を読めませんでした。"}));
    } else if (before.pending.kind === "save") {
      setPresets(all => ({...all,[reply.preset]:reply.theme}));
      update(entryKey,value => ({...value,saved:before.pending!.values!,pending:null,error:null}));
    } else {
      update(entryKey,value => ({...value,saved:{...reply.values!},draft:{...reply.values!},loaded:true,pending:null,error:null}));
    }
  };
  const receiveWindow = (event: Event) => {
    const reply = (event as CustomEvent<{open:boolean;error?:string}>).detail;
    if (!reply) return;
    if (reply.error) setWindowError(reply.error);
    if (reply.open) props.onOpen(); else props.onClose();
  };
  window.addEventListener("gfp:appearance",receive);
  window.addEventListener("gfp:appearance-window",receiveWindow);
  createEffect(() => props.open, open => {
    if (open) setWindowError(null);
    postAppearanceWindow({type:open ? "open" : "close"});
  },{defer:true});
  createEffect(() => {
    const current = context();
    const value = entry(key(current.preset,current.theme));
    return {current,value,ack:ack(),themeSaving:props.themeSaving,themeError:props.themeError,
      presets:presets(),catalogLoaded:catalogLoaded(),catalogBusy:!!catalogPending(),catalogError:catalogError(),catalogMessage:catalogMessage()};
  }, ({current,value,ack,themeSaving,themeError,presets,catalogLoaded,catalogBusy,catalogError,catalogMessage}) => {
    postAppearanceWindow({type:"state",state:{...current,version:++version,ack,themeSaving,themeError,
      presets,catalogLoaded,catalogBusy,catalogError,catalogMessage,
      state:{saved:value.saved,draft:value.draft,loaded:value.loaded,busy:value.pending?.kind ?? null,error:value.error}}});
  });
  onCleanup(() => {
    window.removeEventListener("gfp:appearance",receive);
    window.removeEventListener("gfp:appearance-window",receiveWindow);
    for (const timer of timers.values()) clearTimeout(timer);
  });
  return <>
    <Show when={windowError()}>{error => <div class="appearance-window-error" role="alert">{error()} <button onClick={() => setWindowError(null)}>閉じる</button></div>}</Show>
    <Show when={context()} keyed>{current => {
      applyTheme(current.theme);
      return <EditorHostProvider config={appearanceHostConfig}>
        <AppearanceController theme={current.theme} epoch={current.epoch} open={props.open} onOpen={props.onOpen} onClose={props.onClose}
          entry={() => entry(key(current.preset,current.theme))} request={kind => request(current.preset,current.theme,kind)} update={change => update(key(current.preset,current.theme),change)}
          catalogLoaded={catalogLoaded()} catalogAction={requestCatalog}
          ack={ack} acknowledge={setAck} onTheme={props.onTheme} />
      </EditorHostProvider>;
    }}</Show>
  </>;
}

function AppearanceController(props: {catalogLoaded:boolean;catalogAction:(kind:"list"|"create"|"select"|"overwrite",name?:string)=>void;theme:string;epoch:number;open:boolean;onOpen:()=>void;onClose:()=>void;onTheme:(id:string)=>void;entry:()=>Entry;request:(kind:"get"|"save")=>void;update:(change:(value:Entry)=>Entry)=>void;ack:()=>AppearanceView["ack"];acknowledge:(ack:AppearanceView["ack"])=>void}) {
  const host = useAppearanceFields(() => props.entry().draft, (_id,_value,draft) => {
    if (props.entry().loaded && props.entry().pending?.kind !== "get") props.update(value => ({...value,draft,error:null}));
  });
  createEffect(() => props.open, open => { if (open) host.enable(); else host.disable(); });
  const offMode = host.onModeChange(mode => {
    if (mode === "on" && !props.open) props.onOpen();
    if (mode === "off" && props.open) props.onClose();
  });
  const receiveAction = (event: Event) => {
    const action = (event as CustomEvent<AppearanceAction>).detail;
    if (!action || !Number.isSafeInteger(action.seq) || action.seq < 1) return;
    const ack = props.ack();
    if (ack?.client_id === action.client_id && action.seq <= ack.seq) return;
    props.acknowledge({client_id:action.client_id,seq:action.seq});
    if (action.theme !== props.theme || action.epoch !== props.epoch) return;
    if (action.intent === "update_default") { props.catalogAction("overwrite","default"); return; }
    if (action.intent === "create_preset") { props.catalogAction("create",action.name); return; }
    if (action.intent === "choose_preset") { props.catalogAction("select",action.name); return; }
    if (action.intent === "reload_presets") { props.catalogAction("list"); return; }
    if (action.intent === "choose_theme") {
      if (THEMES.some(theme => theme.id === action.theme_id)) props.onTheme(action.theme_id);
      return;
    }
    const current = props.entry();
    if (action.intent === "reload") { props.request("get"); return; }
    if (!current.loaded || current.pending?.kind === "get") return;
    if (action.intent === "set") {
      if (acceptsAppearanceValue(action.field,action.value)) host.setValue(action.field,action.value);
    } else if (action.intent === "reset_field") {
      const field = host.getField(action.field);
      if (field) host.setValue(field.id,field.initial);
    } else if (!current.pending) {
      if (action.intent === "save") props.request("save");
      if (action.intent === "restore") props.update(value => ({...value,draft:{...value.saved},error:null}));
      if (action.intent === "reset") props.update(value => ({...value,draft:{},error:null}));
    }
  };
  window.addEventListener("gfp:appearance-action",receiveAction);
  createEffect(() => props.catalogLoaded && !props.entry().loaded && !props.entry().pending && !props.entry().error, shouldGet => {
    if (shouldGet) props.request("get");
  });
  onCleanup(() => { offMode(); window.removeEventListener("gfp:appearance-action",receiveAction); });
  return null;
}
