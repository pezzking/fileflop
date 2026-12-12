// The stand-in editor's program (see index.html). It speaks the messages of the real editors' bridge, with
// its own prefix: `samplecraft:ready` once it listens, `samplecraft:open` (name, bytes) from the page,
// `samplecraft:save` (name, saveAs, bytes, and export for an export), `samplecraft:dirty` (dirty), and it
// shows `samplecraft:saved` when the page sends it. Only a same-origin parent is answered.

const $ = (id) => document.getElementById(id);
const show = (id, text) => { $(id).textContent = text; };

export default async function init(options) {
  const url = new URL(options.module_or_path, import.meta.url);
  await WebAssembly.instantiateStreaming(fetch(url));
  show('wasm', 'ran');
  start();
}

function start() {
  try {
    const worker = new Worker(new URL('./samplecraft-worker-9d1e7c3b5a2f4680.js', import.meta.url), { type: 'module' });
    worker.addEventListener('message', (e) => { show('worker', String(e.data)); worker.terminate(); });
    worker.addEventListener('error', () => show('worker', 'refused'));
    worker.postMessage('ping');
  } catch (_) {
    show('worker', 'refused');
  }
  // A request outside the editor's own folder: Fileflop's policy should stop it.
  fetch('/api/state').then(() => show('outside', 'reached'), () => show('outside', 'blocked'));

  const params = new URLSearchParams(location.search);
  let parent = null;
  if (params.get('host') === 'parent' && window.parent !== window) {
    try {
      if (window.parent.location.origin === location.origin) parent = window.parent;
    } catch (_) {
      parent = null;
    }
  }
  show('host', parent ? 'connected' : 'none');
  show('author', params.get('author') || '');

  let name = 'document.txt';
  let dirty = false;
  const post = (message, transfer) => { if (parent) parent.postMessage(message, location.origin, transfer || []); };
  const setDirty = (d) => {
    if (d !== dirty) {
      dirty = d;
      post({ type: 'samplecraft:dirty', dirty: d });
    }
  };
  const save = (fileName, saveAs, text, more) => {
    const bytes = new TextEncoder().encode(text).buffer;
    post(Object.assign({ type: 'samplecraft:save', name: fileName, saveAs, bytes }, more || {}), [bytes]);
  };

  window.addEventListener('message', (e) => {
    if (!parent || e.source !== parent || e.origin !== location.origin) return;
    const m = e.data;
    if (!m || typeof m.type !== 'string') return;
    if (m.type === 'samplecraft:open') {
      name = String(m.name || 'document.txt');
      show('name', name);
      $('text').value = new TextDecoder().decode(m.bytes);
      setDirty(false);
    } else if (m.type === 'samplecraft:saved') {
      show('saved', String(m.name || ''));
    }
  });
  $('text').addEventListener('input', () => setDirty(true));
  $('save').addEventListener('click', () => { save(name, false, $('text').value); setDirty(false); });
  $('save-as').addEventListener('click', () => {
    const other = $('as').value.trim();
    if (!other) return;
    save(other, true, $('text').value);
    name = other;
    show('name', name);
    setDirty(false);
  });
  $('export').addEventListener('click', () => {
    save(name.replace(/\.[^.]*$/, '') + ' (export).txt', false, $('text').value.toUpperCase(), { export: true });
  });

  post({ type: 'samplecraft:ready', version: '1', appVersion: '0.0.1', file: false });
}
