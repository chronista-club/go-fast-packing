import {test, expect} from "bun:test";
import {emptyCreo, receiveCreo} from "./creo-state";
const atlas={id:"atl_a",name:"A",path:"/a"};
test("案件切替と古い要求の応答を採用しない",()=>{
  const state={...emptyCreo("B"),pending:"new"};
  for (const reply of [
    {project_id:"A",request_id:"new",connected:true,atlases:[atlas],selected:atlas},
    {project_id:"B",request_id:"old",connected:true,atlases:[atlas],selected:atlas},
  ]) expect(receiveCreo(state,reply)).toBe(state);
  const received=receiveCreo(state,{project_id:"B",request_id:"new",connected:true,atlases:[atlas],selected:atlas});
  expect(received.connected).toBe(true);
  expect(received.selected).toEqual(atlas);
  expect(received.pending).toBeUndefined();
});
test("認証失敗とタイムアウト後は接続済みを表示せず遅延応答も捨てる",()=>{
  const state={...emptyCreo("A"),pending:"r",connected:true,atlases:[atlas],selected:atlas};
  const failed=receiveCreo(state,{project_id:"A",request_id:"r",connected:false,error:"再接続してください",selected:atlas});
  expect(failed.connected).toBe(false);
  expect(failed.atlases).toEqual([]);
  expect(failed.selected).toEqual(atlas);
  expect(failed.error).toBe("再接続してください");
  const late={project_id:"A",request_id:"r",connected:true,atlases:[atlas]};
  expect(receiveCreo(failed,late)).toBe(failed);
});
