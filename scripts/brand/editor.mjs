import { readModel, updateLogo } from './logo-model.mjs';

const source = JSON.parse(document.getElementById('logo-source').textContent);
let current = updateLogo(source);
const preview = document.getElementById('preview');
const controls = document.getElementById('controls');
const status = document.getElementById('status');
const output = document.getElementById('export');
const samples = [...document.querySelectorAll('[data-logo-sample]')];

function render() {
  preview.innerHTML = current;
  for (const sample of samples) sample.innerHTML = current;
  if (!output.hidden) exportSvg();
}

function update(patch) {
  try {
    const next = updateLogo(current, patch);
    current = next;
    render();
    status.textContent = '調整中 · laneを切り替える前にSVGを書き出してください。';
  } catch (error) {
    status.textContent = error.message;
    mountControls();
  }
}

function mountControls() {
  controls.replaceChildren();
  const model = readModel(current);
  for (const [key, field] of Object.entries(model.parameters)) {
    const row = document.createElement('label'); row.className = 'control';
    const name = document.createElement('span'); name.textContent = field.label;
    row.append(name);
    if (field.type === 'number') {
      const inputs = ['range', 'number'].map(type => {
        const input = document.createElement('input');
        input.type = type; input.min = field.min; input.max = field.max; input.step = field.step;
        input.value = field.value; input.name = type === 'range' ? key : `${key}-number`;
        input.setAttribute('aria-label', field.label + (type === 'number' ? ' 数値' : ''));
        return input;
      });
      for (const input of inputs) input.addEventListener('input', () => {
        if (!input.checkValidity() || input.value === '') return;
        for (const other of inputs) other.value = input.value;
        update({[key]: input.valueAsNumber});
      });
      row.append(...inputs);
    } else {
      const input = document.createElement('input'); input.type = 'color';
      input.name = key; input.value = field.value; input.setAttribute('aria-label', field.label);
      input.addEventListener('input', () => update({[key]: input.value}));
      row.append(input);
    }
    controls.append(row);
  }
}

function exportSvg() {
  output.hidden = false;
  document.getElementById('export-help').hidden = false;
  output.value = current;
}

document.getElementById('export-button').addEventListener('click', () => {
  exportSvg(); output.focus(); output.select();
  status.textContent = 'SVGを選択しました。コピーして .svg として保存できます。';
});
document.getElementById('reset-button').addEventListener('click', () => {
  current = updateLogo(source); mountControls(); render(); status.textContent = '正本の設定に戻しました。';
});
document.getElementById('load-svg').addEventListener('change', async event => {
  const file = event.target.files[0]; if (!file) return;
  try {
    if (file.size > 1024 * 1024) throw new Error('SVGは1 MiB以内で読み込んでください');
    const next = updateLogo(await file.text());
    current = next; mountControls(); render(); status.textContent = `${file.name} を読み込みました。`;
  } catch (error) { status.textContent = error.message; }
  event.target.value = '';
});
document.getElementById('theme-button').addEventListener('click', event => {
  const dark = document.getElementById('stage').classList.toggle('dark');
  event.target.textContent = dark ? '明るい背景' : '暗い背景';
});
mountControls(); render();
