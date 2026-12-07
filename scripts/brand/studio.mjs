import * as THREE from 'three';
import {OrbitControls} from 'three/addons/controls/OrbitControls.js';
import {createLogo3D} from './logo-3d.mjs';
import {readModel, updateLogo} from './logo-model.mjs';
import {getStudioSettings, setStudioSettings, studioFields} from './studio-settings.mjs';
import grainShader from './grain.glsl';

const initial = JSON.parse(document.getElementById('studio-data').textContent);
let source = updateLogo(initial.source);
let savedSource = source;
let revision = initial.revision;
let settings = getStudioSettings(source);
const status = document.getElementById('status');
const viewport = document.getElementById('viewport');
const canvas = document.getElementById('scene');
let renderer, scene, camera, orbit, floor, key, fill, logo;
let materials = [];
let autoRotate = false;
const uniforms = {uGrainStrength:{value:settings.grainStrength}, uGrainScale:{value:settings.grainScale}};
const draftKey = 'gfp-logo-generator:draft:v1';

try {
  const draft = JSON.parse(localStorage.getItem(draftKey) || 'null');
  if (draft?.revision === revision && draft.source) {
    getStudioSettings(draft.source);
    source = updateLogo(draft.source);
    settings = getStudioSettings(source);
  }
} catch { /* 保存SVGだけでも再開できる。storageが使えない埋込面は許容する。 */ }

function currentSvg() { return setStudioSettings(source, settings); }
function markChanged() {
  source = currentSvg();
  try { localStorage.setItem(draftKey, JSON.stringify({revision,source})); } catch {}
  status.textContent = '調整中 · 「保存」でSVGの正本に反映します。';
}

function grainMaterial(color, name) {
  const material = new THREE.MeshStandardMaterial({color,roughness:settings.roughness,metalness:0,side:THREE.DoubleSide});
  // 接合部で同一平面になる切断面は、下の面→左の面→上面の順に見せる。
  // 2048px書き出しでも、重なった面の深度競合による縞を出さない。
  if (name !== 'lower') {
    material.polygonOffset = true;
    material.polygonOffsetFactor = name === 'top' ? 2 : 1;
    material.polygonOffsetUnits = material.polygonOffsetFactor;
  }
  material.onBeforeCompile = shader => {
    Object.assign(shader.uniforms, uniforms);
    shader.vertexShader = 'varying vec3 vGrainPosition;\n' + shader.vertexShader.replace('#include <begin_vertex>', '#include <begin_vertex>\nvGrainPosition = position;');
    shader.fragmentShader = grainShader + '\n' + shader.fragmentShader;
    shader.fragmentShader = shader.fragmentShader
      .replace('#include <color_fragment>', '#include <color_fragment>\nfloat gfpGrain = pigmentGrain(vGrainPosition);\ndiffuseColor.rgb *= 1.0 + (gfpGrain - 0.5) * uGrainStrength * 2.0;')
      .replace('#include <roughnessmap_fragment>', '#include <roughnessmap_fragment>\nroughnessFactor = clamp(roughnessFactor + (gfpGrain - 0.5) * uGrainStrength * 0.3, 0.2, 1.0);')
      .replace('#include <normal_fragment_maps>', '#include <normal_fragment_maps>\nnormal = pigmentBump(-vViewPosition, normal, gfpGrain * uGrainStrength * 0.005);');
  };
  material.customProgramCacheKey = () => 'gfp-pigment-v1';
  return material;
}

function solidGeometry(part, center) {
  let front = part.front.map(p => new THREE.Vector3(...p));
  const desired = new THREE.Vector3(...part.normal);
  const polygonNormal = new THREE.Vector3();
  for (let i=0;i<front.length;i++) polygonNormal.add(new THREE.Vector3().crossVectors(front[i], front[(i+1)%front.length]));
  if (polygonNormal.dot(desired)<0) front.reverse();
  const contour = front.map(p => part.normal[1] ? new THREE.Vector2(p.x,p.z) : part.normal[2] ? new THREE.Vector2(p.x,p.y) : new THREE.Vector2(p.z,p.y));
  const triangles = THREE.ShapeUtils.triangulateShape(contour, []);
  const back = front.map(p => p.clone().add(new THREE.Vector3(...part.extrusion)));
  const positions = [];
  const triangle = (a,b,c) => { for (const p of [a,b,c]) positions.push((p.x-center.x)/700,(p.y-center.y)/700,(p.z-center.z)/700); };
  for (const indices of triangles) {
    let [a,b,c] = indices;
    const normal = new THREE.Vector3().crossVectors(front[b].clone().sub(front[a]), front[c].clone().sub(front[a]));
    if (normal.dot(desired)<0) [b,c]=[c,b];
    triangle(front[a],front[b],front[c]);
    if (part.extrusion.some(Boolean)) triangle(back[a],back[c],back[b]);
  }
  if (part.extrusion.some(Boolean)) for (let i=0;i<front.length;i++) {
    const j=(i+1)%front.length;
    triangle(front[i],back[i],back[j]); triangle(front[i],back[j],front[j]);
  }
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.Float32BufferAttribute(positions,3));
  geometry.computeVertexNormals();
  return geometry;
}

function rebuildLogo() {
  if (!logo) return;
  for (const child of [...logo.children]) { child.geometry.dispose(); child.material.dispose(); logo.remove(child); }
  const {parts} = createLogo3D(source);
  const bounds = new THREE.Box3();
  for (const part of parts) for (const p of part.front) {
    bounds.expandByPoint(new THREE.Vector3(...p));
    bounds.expandByPoint(new THREE.Vector3(...p).add(new THREE.Vector3(...part.extrusion)));
  }
  const center = bounds.getCenter(new THREE.Vector3());
  materials = [];
  for (const part of parts) {
    const material = grainMaterial(part.color,part.name);
    materials.push(material);
    const mesh = new THREE.Mesh(solidGeometry(part,center),material);
    mesh.name = part.name; mesh.castShadow = true; mesh.receiveShadow = true;
    logo.add(mesh);
  }
  floor.position.y = (bounds.min.y-center.y)/700-0.003;
  const model = readModel(source);
  document.getElementById('source-note').textContent = '厚み ' + model.parameters.topThickness.value + ' · 隙間 ' + model.parameters.openingGap.value + ' · 等角 60° / 120°';
}

function applyAppearance() {
  uniforms.uGrainStrength.value=settings.grainStrength;
  uniforms.uGrainScale.value=settings.grainScale;
  for (const material of materials) material.roughness=settings.roughness;
  if (key) {
    const azimuth=THREE.MathUtils.degToRad(settings.lightAzimuth);
    const elevation=THREE.MathUtils.degToRad(settings.lightElevation);
    key.position.set(4*Math.sin(azimuth)*Math.cos(elevation),4*Math.sin(elevation),4*Math.cos(azimuth)*Math.cos(elevation));
    key.intensity=settings.lightIntensity;
    fill.intensity=settings.fillIntensity;
    scene.background = new THREE.Color(settings.theme==='dark' ? '#18231c' : '#eeeee5');
    floor.material.color.set(settings.theme==='dark' ? '#18231c' : '#eeeee5');
  }
  document.body.dataset.theme=settings.theme;
  document.getElementById('theme').textContent=settings.theme==='dark' ? '明るい背景' : '暗い背景';
  document.getElementById('wordmark').textContent=settings.wordmark;
  document.getElementById('tagline').textContent=settings.tagline;
  document.getElementById('brand-caption').hidden=!settings.showWordmark;
}

function field(parent,key,definition,value,onChange) {
  const label=document.createElement('label'); label.className='field';
  const head=document.createElement('span'); head.className='field-head';
  const name=document.createElement('span'); name.textContent=definition.label;
  const output=document.createElement('output'); output.textContent=String(value);
  head.append(name,output); label.append(head);
  const input=document.createElement('input');
  input.type=definition.type==='color' ? 'color' : 'range';
  input.name=key; input.setAttribute('aria-label',definition.label);
  if (input.type==='range') { input.min=definition.min; input.max=definition.max; input.step=definition.step; }
  // rangeの既定値（0〜100・step=1）で保存値が丸められないよう、範囲を先に設定する。
  input.value=value;
  input.addEventListener('input',()=>{
    const next=input.type==='color' ? input.value : input.valueAsNumber;
    output.textContent=String(next);
    try { onChange(next); markChanged(); } catch(error) { status.textContent=error.message; }
  });
  label.append(input); parent.append(label);
}

function mountControls() {
  for (const id of ['shape-controls','material-controls','light-controls']) document.getElementById(id).replaceChildren();
  const model=readModel(source);
  for (const [key,definition] of Object.entries(model.parameters)) field(document.getElementById('shape-controls'),key,definition,definition.value,value=>{
    source=updateLogo(source,{[key]:value}); rebuildLogo(); applyAppearance();
  });
  for (const [key,definition] of Object.entries(studioFields)) {
    const parent=document.getElementById(key.startsWith('light')||key.startsWith('fill') ? 'light-controls' : 'material-controls');
    field(parent,key,definition,settings[key],value=>{settings[key]=value;applyAppearance();});
  }
  for (const key of ['wordmark','tagline']) document.getElementById(key+'-input').value=settings[key];
  document.getElementById('show-wordmark').checked=settings.showWordmark;
}

function updateCamera(aspect) {
  const height=Math.max(1.55,1.22/aspect);
  camera.left=-height*aspect/2; camera.right=height*aspect/2;
  camera.top=height/2; camera.bottom=-height/2;
  camera.updateProjectionMatrix();
}
function resize() {
  const width=viewport.clientWidth, height=viewport.clientHeight;
  if (!width||!height) return;
  renderer.setSize(width,height,false); updateCamera(width/height);
}
function resetCamera() {
  autoRotate=false; orbit.autoRotate=false;
  document.getElementById('rotation').setAttribute('aria-pressed','false');
  document.getElementById('rotation').textContent='自動回転';
  // 減衰中の回転を消費してから、3軸が同じ長さの等角カメラへ戻す。
  orbit.enableDamping=false; orbit.update();
  camera.position.set(3,3,3); camera.zoom=1; orbit.target.set(0,0,0);
  camera.updateProjectionMatrix(); orbit.update(); orbit.enableDamping=true;
  document.getElementById('view-label').textContent='ISOMETRIC VIEW';
}
function download(blob,filename) {
  const link=document.createElement('a'); link.href=URL.createObjectURL(blob); link.download=filename; link.click();
  setTimeout(()=>URL.revokeObjectURL(link.href),30000);
}
function showExportLink(url,label) {
  const link=document.createElement('a'); link.href=url; link.target='_blank'; link.rel='noopener'; link.textContent=label;
  status.replaceChildren('書き出しました · ',link);
}

async function exportPng(transparent) {
  const pixelRatio=renderer.getPixelRatio(), size=renderer.getSize(new THREE.Vector2()), background=scene.background;
  const cameraZoom=camera.zoom;
  try {
    renderer.setPixelRatio(1); renderer.setSize(2048,2048,false); updateCamera(1);
    if (transparent) { scene.background=null; floor.visible=false; renderer.setClearAlpha(0); }
    renderer.render(scene,camera);
    const output=document.createElement('canvas'); output.width=2048; output.height=2048;
    const context=output.getContext('2d'); context.drawImage(canvas,0,0);
    if (settings.showWordmark) {
      context.textAlign='center';
      context.fillStyle=settings.theme==='dark'&&!transparent ? '#e5ecdf' : '#23452f';
      context.font='600 82px -apple-system, BlinkMacSystemFont, sans-serif';
      context.fillText(settings.wordmark,1024,1870,1800);
      context.font='400 35px -apple-system, BlinkMacSystemFont, sans-serif';
      context.fillText(settings.tagline,1024,1950,1800);
    }
    const blob=await new Promise(resolve=>output.toBlob(resolve,'image/png'));
    if (!blob) throw new Error('PNGの生成に失敗しました');
    if (initial.apiBase) {
      const response=await fetch(initial.apiBase+'/export/png',{method:'POST',headers:{'Content-Type':'image/png','X-GFP-Token':initial.token},body:blob});
      if (!response.ok) throw new Error('画像の保存に失敗しました');
      const result=await response.json(); showExportLink(initial.apiBase+result.url,'PNGを開く');
    } else { download(blob,transparent?'gfp-logo-transparent.png':'gfp-logo.png'); status.textContent='2048pxのPNGを書き出しました。'; }
  } catch(error) { status.textContent=error.message; }
  finally { renderer.setPixelRatio(pixelRatio); renderer.setSize(size.x,size.y,false); scene.background=background; floor.visible=true; camera.zoom=cameraZoom; updateCamera(size.x/size.y); }
}

document.getElementById('save').addEventListener('click',async event=>{
  const button=event.target; button.disabled=true;
  try {
    const svg=currentSvg();
    if (initial.apiBase) {
      const response=await fetch(initial.apiBase+'/save',{method:'POST',headers:{'Content-Type':'application/json','X-GFP-Token':initial.token},body:JSON.stringify({svg,revision})});
      const result=await response.json(); if (!response.ok) throw new Error(result.error);
      revision=result.revision;
    } else download(new Blob([svg],{type:'image/svg+xml'}),'gfp-logo.svg');
    source=svg; savedSource=svg;
    try {localStorage.removeItem(draftKey);} catch {}
    status.textContent='保存しました。形・配色・質感・光・表記をSVGから再開できます。';
  } catch(error) {status.textContent=error.message;} finally {button.disabled=false;}
});
document.getElementById('svg-export').addEventListener('click',()=>download(new Blob([currentSvg()],{type:'image/svg+xml'}),'gfp-logo.svg'));
document.getElementById('png-export').addEventListener('click',()=>exportPng(false));
document.getElementById('transparent-export').addEventListener('click',()=>exportPng(true));
document.getElementById('svg-load').addEventListener('change',async event=>{
  try {
    const file=event.target.files[0]; if (!file) return;
    if (file.size>1024*1024) throw new Error('SVGは1 MiB以内で読み込んでください');
    const next=updateLogo(await file.text()); const nextSettings=getStudioSettings(next);
    source=next; settings=nextSettings; mountControls(); rebuildLogo(); applyAppearance(); markChanged();
  } catch(error) {status.textContent=error.message;} finally {event.target.value='';}
});
document.getElementById('reset').addEventListener('click',()=>{source=savedSource;settings=getStudioSettings(source);mountControls();rebuildLogo();applyAppearance();try{localStorage.removeItem(draftKey);}catch{}status.textContent='保存した設定に戻しました。';});
document.getElementById('theme').addEventListener('click',()=>{settings.theme=settings.theme==='light'?'dark':'light';applyAppearance();markChanged();});
document.getElementById('camera-reset').addEventListener('click',resetCamera);
document.getElementById('rotation').addEventListener('click',event=>{autoRotate=!autoRotate;orbit.autoRotate=autoRotate;event.target.setAttribute('aria-pressed',String(autoRotate));event.target.textContent=autoRotate?'回転を止める':'自動回転';if(autoRotate)document.getElementById('view-label').textContent='ORBIT VIEW';});
for (const key of ['wordmark','tagline']) document.getElementById(key+'-input').addEventListener('input',event=>{settings[key]=event.target.value;applyAppearance();markChanged();});
document.getElementById('show-wordmark').addEventListener('change',event=>{settings.showWordmark=event.target.checked;applyAppearance();markChanged();});
for (const button of document.querySelectorAll('[data-tab]')) button.addEventListener('click',()=>{
  for (const tab of document.querySelectorAll('[data-tab]')) tab.setAttribute('aria-selected',String(tab===button));
  for (const panel of document.querySelectorAll('[data-panel]')) panel.hidden=panel.dataset.panel!==button.dataset.tab;
});

try {
  renderer=new THREE.WebGLRenderer({canvas,antialias:true,alpha:true,preserveDrawingBuffer:true});
  renderer.setPixelRatio(Math.min(devicePixelRatio,2));
  renderer.outputColorSpace=THREE.SRGBColorSpace; renderer.toneMapping=THREE.ACESFilmicToneMapping; renderer.toneMappingExposure=1;
  renderer.shadowMap.enabled=true; renderer.shadowMap.type=THREE.PCFShadowMap;
  renderer.debug.onShaderError=(gl,program,vertex,fragment)=>{throw new Error('シェーダーのコンパイルに失敗しました: '+gl.getShaderInfoLog(fragment));};
  scene=new THREE.Scene(); camera=new THREE.OrthographicCamera(-1,1,1,-1,0.1,30);
  orbit=new OrbitControls(camera,canvas); orbit.enableDamping=true; orbit.dampingFactor=0.09; orbit.enablePan=false; orbit.minZoom=0.65; orbit.maxZoom=2.5; orbit.maxPolarAngle=Math.PI*0.8; orbit.autoRotateSpeed=0.75;
  orbit.addEventListener('start',()=>{document.getElementById('view-label').textContent='ORBIT VIEW';});
  logo=new THREE.Group(); scene.add(logo);
  floor=new THREE.Mesh(new THREE.PlaneGeometry(200,200),new THREE.MeshStandardMaterial({color:'#eeeee5',roughness:1,metalness:0}));floor.rotation.x=-Math.PI/2;floor.receiveShadow=true;scene.add(floor);
  key=new THREE.DirectionalLight('#fff5df',settings.lightIntensity);key.castShadow=true;key.shadow.mapSize.set(2048,2048);key.shadow.camera.left=-1.2;key.shadow.camera.right=1.2;key.shadow.camera.top=1.2;key.shadow.camera.bottom=-1.2;key.shadow.camera.near=0.1;key.shadow.camera.far=12;key.shadow.bias=-0.0002;key.shadow.normalBias=0.004;key.shadow.radius=4;scene.add(key);
  fill=new THREE.HemisphereLight('#f9fff4','#70806d',settings.fillIntensity);scene.add(fill);
  const rim=new THREE.DirectionalLight('#ecf4ff',0.7);rim.position.set(2,2,-3);scene.add(rim);
  mountControls(); rebuildLogo(); applyAppearance(); resetCamera(); resize();
  new ResizeObserver(resize).observe(viewport);
  renderer.render(scene,camera);
  status.textContent='ドラッグで回転できます。質感と光を調整して、SVGへ保存。';
  renderer.setAnimationLoop(()=>{orbit.update();renderer.render(scene,camera);});
  canvas.dataset.renderState='ready';
} catch(error) {
  const errorView=document.createElement('div');errorView.className='error';errorView.textContent='3D表示を開始できませんでした。\n'+error.message;viewport.append(errorView);status.textContent=error.message;
}
