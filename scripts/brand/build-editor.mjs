import { build } from 'esbuild';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { updateLogo } from './logo-model.mjs';

const source = readFileSync(new URL('../../assets/brand/source.svg', import.meta.url), 'utf8');
const canonical = updateLogo(source);
if (canonical !== source) throw new Error('source.svg の描画が設定値と一致しません。logo-model.mjs で再生成してください。');
const template = readFileSync(new URL('./editor.html', import.meta.url), 'utf8');
const bundle = await build({entryPoints:[fileURLToPath(new URL('./editor.mjs', import.meta.url))],bundle:true,write:false,format:'iife',target:'es2022'});
const content = template.replace('__LOGO_SOURCE__', JSON.stringify(source).replace(/</g, '\\u003c')).replace('__EDITOR_SCRIPT__', bundle.outputFiles[0].text.replace(/<\/script/gi, '<\\/script'));
const directory = new URL('../../output/brand/', import.meta.url);
mkdirSync(directory, {recursive:true});
writeFileSync(new URL('gfp-logo-editor.board.html', directory), content);
console.log('Built output/brand/gfp-logo-editor.board.html');
