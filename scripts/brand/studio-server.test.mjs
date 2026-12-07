import {test, expect} from 'bun:test';
import {mkdtemp, readFile, writeFile, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {updateLogo} from './logo-model.mjs';
const api = await import('./studio-server.mjs').catch(error => {
  if (error.code === 'ERR_MODULE_NOT_FOUND' || error.code === 'MODULE_NOT_FOUND') return {};
  throw error;
});

test('saving persists the SVG atomically and rejects stale, invalid or unauthorised writes', async () => {
  expect(typeof api.createStudioServer).toBe('function');
  const directory=await mkdtemp(join(tmpdir(),'gfp-logo-generator-'));
  const original=await readFile(new URL('../../assets/brand/source.svg',import.meta.url),'utf8');
  await writeFile(join(directory,'source.svg'),original);
  const {server,token}=api.createStudioServer({assetDir:directory,webDir:directory});
  try {
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const base='http://127.0.0.1:'+server.address().port;
    const revision=api.svgRevision(original);
    const changed=updateLogo(original,{topThickness:42});
    const save=(svg,rev,auth=token)=>fetch(base+'/save',{method:'POST',headers:{'Content-Type':'application/json','X-GFP-Token':auth},body:JSON.stringify({svg,revision:rev})});
    expect((await save(changed,revision,'wrong')).status).toBe(403);
    expect((await save('<svg/>',revision)).status).toBe(400);
    expect(await readFile(join(directory,'source.svg'),'utf8')).toBe(original);
    const response=await save(changed,revision);
    expect(response.status).toBe(200);
    expect((await response.json()).revision).toBe(api.svgRevision(changed));
    expect(await readFile(join(directory,'source.svg'),'utf8')).toBe(changed);
    expect((await save(original,revision)).status).toBe(409);
    expect(await readFile(join(directory,'source.svg'),'utf8')).toBe(changed);
  } finally {
    await new Promise(resolve=>server.close(resolve));
    await rm(directory,{recursive:true,force:true});
  }
});
