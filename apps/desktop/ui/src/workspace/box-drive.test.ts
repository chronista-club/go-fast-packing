import { expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../scripts/solid-plugin.mjs";
import { Window, type HTMLButtonElement } from "happy-dom";

test("Box Driveのルートから案件と資料を辿り、案件フォルダを直接開く", async () => {
  const result = await build({
    stdin: { contents: `import {render} from '@solidjs/web'; import {createComponent, flush} from 'solid-js'; import BoxDiscovery from './components/BoxDiscovery';
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const origDispatch = window.dispatchEvent.bind(window);
      window.dispatchEvent = function(e) { const r = origDispatch(e); try { flush(); } catch {} return r; };
      render(() => createComponent(BoxDiscovery, {folder:{id:'drive:',name:'案件'}, onClose(){}, onOpenCase(folder){window.opened=folder;}}), document.getElementById('root'));
      flush();`, resolveDir:import.meta.dir,loader:"tsx" },
    bundle:true,write:false,format:"iife",platform:"browser",plugins:[solidPlugin()],
  });
  const win = new Window({settings:{enableJavaScriptEvaluation:true,suppressInsecureJavaScriptEnvironmentWarning:true}});
  const requests: any[] = [];
  Object.assign(win,{ipc:{postMessage:(raw:string) => requests.push(JSON.parse(raw))}});
  win.document.body.innerHTML='<div id="root"></div>';
  try {
    win.eval(result.outputFiles![0].text);
    const open = () => win.document.querySelector<HTMLButtonElement>('.box-case-open button')!;
    expect(open().disabled).toBe(true);
    const reply = (items: object[]) => win.dispatchEvent(new win.CustomEvent('gfp:box-items',{detail:{request_id:requests.at(-1).request_id,items}}));
    reply([{id:'drive:松沼店',name:'松沼店',type:'folder'}]);
    win.document.querySelector<HTMLButtonElement>('.box-discovery-item')!.click();
    expect(requests.at(-1).folder_id).toBe('drive:松沼店');
    reply([{id:'drive:松沼店/見積図',name:'見積図',type:'folder'}]);
    win.document.querySelector<HTMLButtonElement>('.box-discovery-item')!.click();
    reply([{id:'drive:松沼店/見積図/意匠.pdf',name:'意匠.pdf',type:'file'}]);
    open().click();
    expect((win as any).opened).toEqual({id:'drive:松沼店',name:'松沼店',type:'folder'});
    expect(win.document.querySelector('.box-case-open')!.textContent).toContain('Box Drive');
    expect(win.document.querySelector('.box-case-open')!.textContent).not.toContain('この Mac に保存');
    win.document.querySelector<HTMLButtonElement>('.box-discovery-item')!.click();
    expect(win.document.querySelector('.box-discovery-detail')!.textContent).toContain('Box Drive内の資料');
  } finally { win.happyDOM.abort(); }
});
