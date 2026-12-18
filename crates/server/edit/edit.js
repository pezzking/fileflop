// The framing page of "Edit in …" (crates/server/src/editors.rs): asks Fileflop which editor opens the file,
// loads that editor in a frame with `?host=parent`, hands it the file when it says it is ready, and takes
// every file it saves to the server. Messages are taken only from that frame's own window, on Fileflop's own
// address, and sent only there. Everything from the address or the server goes on the page as text.
'use strict';

(function () {
  const $ = (id) => document.getElementById(id);
  const params = new URLSearchParams(location.search);
  const me = 'edit-' + Math.random().toString(36).slice(2, 10);
  const ORIGIN = location.origin;

  /** What is open: the place, the folder, the file's name and the stamp of the version the editor has. */
  let current = null;
  /** What the server said about the file (`GET /api/edit`). */
  let info = null;
  /** Saving over the file is allowed (else copies go to the home, or nothing can be saved). */
  let maySave = false;
  /** Opened to look at (`&view=1`, the eye in Fileflop): nothing is saved until the person chooses to edit. */
  let viewing = params.get('view') === '1';
  let editorDirty = false;
  let saving = 0;
  let failed = false;
  let opened = false;
  /** A save waits for the person to choose (a dialog is open). */
  let asking = false;
  /** Something was saved since the page opened. */
  let savedOnce = false;
  let queue = Promise.resolve();
  let toastTimer = 0;
  let peekTimer = 0;
  let lastState = '';
  /** The file, being read while the editor starts (null: not, or used). */
  let ahead = null;

  // ───────── showing ─────────

  function el(tag, text, cls) {
    const e = document.createElement(tag);
    if (text !== undefined) e.textContent = text;
    if (cls) e.className = cls;
    return e;
  }

  function setState() {
    let state = 'saved';
    let text = savedOnce ? 'Saved' : 'No changes';
    if (asking) {
      state = 'asking';
      text = 'Not saved yet';
    } else if (saving > 0) {
      state = 'saving';
      text = 'Saving';
    } else if (failed) {
      state = 'failed';
      text = 'Not saved';
    } else if (viewing && opened) {
      state = 'look';
      text = 'Viewing';
    } else if (editorDirty) {
      state = 'unsaved';
      text = 'Unsaved changes';
    } else if (!opened) {
      state = 'opening';
      text = 'Opening';
    } else if (!maySave && info && !info.copies) {
      state = 'look';
      text = 'Look only';
    }
    $('state').dataset.state = state;
    $('state').title = text;
    $('state-text').textContent = text;
    // The bar is out of the way while the editor works: it stays while there is something to answer or
    // nothing is open yet, and shows itself for a moment when what it says matters (viewing, a failed save).
    const stays = !opened || state === 'failed' || state === 'asking';
    $('bar').classList.toggle('pinned', stays);
    $('bar').classList.toggle('still', !opened);
    if (state !== lastState) {
      const was = lastState;
      lastState = state;
      if (!stays && (was === 'opening' || was === 'failed' || was === 'asking' || state === 'look')) peek(was === 'opening' ? 4000 : 2500);
    }
  }

  /** Shows the bar for a moment. */
  function peek(ms) {
    $('bar').classList.add('peek');
    clearTimeout(peekTimer);
    peekTimer = setTimeout(() => $('bar').classList.remove('peek'), ms);
  }

  /** From looking to editing: the same file stays open, and what the place allows is said as for any edit. */
  function stopViewing() {
    if (!viewing) return;
    viewing = false;
    $('edit').hidden = true;
    sayOpen(false);
    showNote();
    setState();
  }

  /** The line under the bar: what the place allows (when editing and saving over the file isn't), and what
   *  the server says about a file handed to the editor under another name (macros that aren't kept). */
  function showNote() {
    if (!info) return;
    const lines = [];
    if (!viewing && !maySave) {
      lines.push(info.copies
        ? 'You can look here, but not change this file. Saving keeps a copy in ' + info.copies + '.'
        : 'You can look at this file, but changes can\'t be saved. ' + info.why);
    }
    if (info.note && current && current.handed) lines.push(info.note);
    $('note').textContent = lines.join(' ');
    $('note').hidden = !lines.length;
  }

  // ───────── who else has it open ─────────

  let toldOpen = false;

  /** Says which file is open here (`last`: none any more), and shows who else edits it. Nobody is kept waiting. */
  async function sayOpen(last) {
    if (!current || (last && !toldOpen)) return;
    const here = current;
    const said = last ? {} : { root: here.root, path: here.path, editing: !viewing && maySave };
    toldOpen = !last;
    try {
      const r = await fetch('/api/open', {
        method: 'POST',
        credentials: 'same-origin',
        keepalive: last === true,
        headers: { 'X-Fileflop': me, 'Content-Type': 'application/json' },
        body: JSON.stringify(said),
      });
      if (last || here !== current) return;
      const who = r.ok ? Object.values(await r.json()).flat().filter((p) => p.editing).map((p) => p.name) : [];
      const names = who.length > 1 ? who.slice(0, -1).join(', ') + ' and ' + who[who.length - 1] : who[0];
      $('others').textContent = who.length ? names + (who.length > 1 ? ' are' : ' is') + ' editing this too. Whoever saves last is asked which version to keep.' : '';
      $('others').hidden = !who.length;
    } catch (_) { /* (Not reached: said again in a moment.) */ }
  }

  setInterval(() => sayOpen(false), 20000);
  document.addEventListener('visibilitychange', () => { if (!document.hidden) sayOpen(false); });
  window.addEventListener('pagehide', () => sayOpen(true));
  window.addEventListener('pageshow', (e) => { if (e.persisted) sayOpen(false); });

  function where(i) {
    const dir = i.dir === '/' ? '' : i.dir.replace(/^\//, '').split('/').join(' › ');
    return dir ? i.place + ' › ' + dir : i.place;
  }

  function showFile() {
    $('name').textContent = current.name;
    $('where').textContent = where({ place: current.place, dir: current.dir });
    document.title = current.name + ' · Fileflop';
    // Back to the folder the file is in (the page opens `#open=<place>&path=<folder>`, as links in mails do).
    $('back').href = '/#open=' + encodeURIComponent(current.root) + '&path=' + encodeURIComponent(current.dir);
  }

  /** A whole-page message instead of the editor: a heading, a sentence, and what can be done. */
  function message(title, text, actions) {
    $('loading').hidden = true;
    $('frame').hidden = true;
    $('state').hidden = true;
    $('message-title').textContent = title;
    $('message-text').textContent = text;
    const box = $('message-actions');
    box.replaceChildren();
    for (const a of actions || []) box.append(a);
    $('message').hidden = false;
  }

  function linkButton(text, href, main) {
    const a = el('a', text, 'button' + (main ? ' main' : ''));
    a.href = href;
    return a;
  }

  function button(text, main, onClick) {
    const b = el('button', text, main ? 'main' : undefined);
    b.type = 'button';
    b.addEventListener('click', onClick);
    return b;
  }

  function toast(text) {
    const t = $('toast');
    t.textContent = text;
    t.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { t.hidden = true; }, 4000);
  }

  /** Asks, with buttons; resolves with the chosen one's key (the last one, or Escape: "cancel"). */
  function ask(title, text, choices) {
    return new Promise((resolve) => {
      $('dialog-title').textContent = title;
      $('dialog-text').textContent = text;
      const box = $('dialog-actions');
      box.replaceChildren();
      const done = (key) => {
        $('dialog').hidden = true;
        document.removeEventListener('keydown', onKey, true);
        asking = false;
        setState();
        resolve(key);
      };
      const onKey = (e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          done('cancel');
        }
      };
      for (const c of choices) box.append(button(c.text, c.main, () => done(c.key)));
      document.addEventListener('keydown', onKey, true);
      asking = true;
      setState();
      $('dialog').hidden = false;
      const main = box.querySelector('button.main') || box.querySelector('button');
      if (main) main.focus();
    });
  }

  // ───────── talking to Fileflop ─────────

  async function problemText(r) {
    try {
      const t = (await r.text()).trim();
      if (t && t.length < 400 && !t.startsWith('<')) return t;
    } catch (_) { /* (nothing to read) */ }
    return 'Fileflop answered with an error (' + r.status + ').';
  }

  async function getInfo(root, path) {
    const r = await fetch('/api/edit?' + new URLSearchParams({ root, path }), { credentials: 'same-origin', cache: 'no-store' });
    if (r.status === 401) {
      const e = new Error('Sign in to Fileflop first, then open the file again.');
      e.signIn = true;
      throw e;
    }
    if (!r.ok) throw new Error(await problemText(r));
    return r.json();
  }

  /** The file's bytes; `made`: the copy LibreOffice makes for the editor (an .odp as a .pptx), asked for
   *  again while the server says it is being made. */
  async function getBytes(made) {
    const q = new URLSearchParams({ root: current.root, path: current.path });
    if (!made) q.set('mode', 'raw');
    for (let tries = 0; ; tries++) {
      const r = await fetch((made ? '/api/edit/made?' : '/api/file?') + q, { credentials: 'same-origin', cache: 'no-store' });
      if (made && r.status === 503 && tries < 150) {
        $('loading-text').textContent = 'Making a copy ' + info.editor_name + ' can open';
        await new Promise((go) => setTimeout(go, 2000));
        continue;
      }
      if (!r.ok) throw new Error(await problemText(r));
      return r.arrayBuffer();
    }
  }

  /** Sends a file to the server; the answer, or a conflict to ask about, or an error with plain words. */
  async function put(how, root, dir, name, bytes) {
    const q = new URLSearchParams({ root, dir, name, how, stamp: how === 'save' ? current.stamp : '', editor: info.editor });
    let r;
    try {
      r = await fetch('/api/edit/save?' + q, {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'X-Fileflop': me, 'Content-Type': 'application/octet-stream' },
        body: new Blob([bytes]),
      });
    } catch (_) {
      return { error: 'Fileflop couldn\'t be reached. Check the connection and try again.' };
    }
    if (r.status === 409) {
      try {
        return { conflict: await r.json() };
      } catch (_) {
        return { error: 'Fileflop refused the save.' };
      }
    }
    if (r.status === 401) return { error: 'You were signed out. Sign in to Fileflop in another tab, then try again.' };
    if (!r.ok) return { error: await problemText(r) };
    return { saved: await r.json() };
  }

  // ───────── the editor ─────────

  function frame() {
    return $('frame');
  }

  function toEditor(message, transfer) {
    const w = frame().contentWindow;
    if (w) w.postMessage(message, ORIGIN, transfer || []);
  }

  /** The file as it is now: its stamp, asked first (a change meanwhile makes the later save ask), and its bytes. */
  async function readFile() {
    const now = await getInfo(current.root, current.path);
    return { stamp: now.stamp, bytes: await getBytes(now.made) };
  }

  async function sendFile() {
    try {
      // (The first time it was read already while the editor started; an editor that starts anew gets it fresh.)
      const early = ahead;
      ahead = null;
      const { stamp, bytes } = (early && await early) || await readFile();
      current.stamp = stamp;
      // (A file the editor reads under another name gets that name: its saves of it go beside the file.)
      toEditor({ type: info.prefix + ':open', name: current.handed || current.name, bytes }, [bytes]);
      opened = true;
      $('loading').hidden = true;
      setState();
    } catch (e) {
      message('The file couldn\'t be read', e.message, [linkButton('Back to Fileflop', '/', true)]);
    }
  }

  function download(name, bytes) {
    const url = URL.createObjectURL(new Blob([bytes]));
    const a = el('a');
    a.href = url;
    a.download = name;
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 60000);
  }

  function dirOf(path) {
    const at = path.lastIndexOf('/');
    return at <= 0 ? '/' : path.slice(0, at);
  }

  /** One file the editor handed over: where it goes, asked about when it would replace something else. */
  /** The name of the newer, zipped kind (`x.docx`) when an editor hands a zipped file for the name of an old
   *  binary office file (`x.doc`, `.xls`, `.ppt`, `.pot`, `.pps`, which start otherwise); else null. */
  function newerKind(name, bytes) {
    const m = /\.(doc|xls|ppt|pot|pps)$/i.exec(name);
    if (!m || bytes.length < 4 || bytes[0] !== 0x50 || bytes[1] !== 0x4b) return null;
    const to = { doc: 'docx', xls: 'xlsx', ppt: 'pptx', pot: 'potx', pps: 'ppsx' }[m[1].toLowerCase()];
    return name.slice(0, name.length - m[1].length) + to;
  }

  async function takeSave(m) {
    let bytes = m.bytes;
    if (bytes instanceof ArrayBuffer) {
      bytes = new Uint8Array(bytes);
    } else if (!(bytes instanceof Uint8Array)) {
      return;
    }
    const given = String(m.name || '').split(/[\\/]/).pop().trim() || current.name;
    // An old .doc, .xls or .ppt is never written over with a file of the newer kind under its old name (a
    // program opening it would go by the name): the save is that file under the newer kind's name, beside it,
    // and the editor's next saves of the old name go there.
    // (So is a save of the name the editor was handed the file under, a .pptm's or an .odp's as a .pptx.)
    const newer = newerKind(given, bytes) || (current.handed && given === current.handed ? given : null);
    const name = newer || given;
    // The opened file is replaced without asking only when the editor saves it under the name it was sent
    // (or last saved as, or the name it knows a copy by that was stored under another) and says it isn't an
    // export. Anything else is a file of its own beside it.
    const isDoc = (name === current.name || (!newer && name === current.alias)) && m.export !== true;
    const own = (given === current.name || given === current.alias || given === current.handed) && m.export !== true;
    const becomesDoc = isDoc || (newer !== null && own) || m.saveAs === true || m.export === false;
    const target = isDoc ? current.name : name;
    let how;
    let root = current.root;
    let dir = current.dir;
    if (viewing) {
      // Opened to look at: a save is a change of mind, so it is asked about once.
      const pick = await ask('You are viewing this file', 'Nothing is saved while viewing. Switch to editing to save this change?', [
        { key: 'cancel', text: 'Keep viewing' },
        { key: 'edit', text: 'Edit and save', main: true },
      ]);
      if (pick !== 'edit') return;
      stopViewing();
    }
    if (!maySave) {
      if (!info.copies) {
        const pick = await ask('This can\'t be saved here', info.why || 'You can look at this file, but not save it.', [
          { key: 'download', text: 'Download it' },
          { key: 'cancel', text: 'Close', main: true },
        ]);
        if (pick === 'download') download(target, bytes);
        return;
      }
      how = 'keep';
    } else {
      how = isDoc ? 'save' : 'new';
    }
    saving++;
    setState();
    try {
      for (;;) {
        const answer = await put(how, root, dir, target, bytes);
        if (answer.saved) {
          const s = answer.saved;
          failed = false;
          savedOnce = true;
          if (becomesDoc) {
            // (Stored under another name than the editor gave it: its next saves of that name come here.)
            current = { root: s.root, path: s.path, dir: dirOf(s.path), name: s.name, alias: s.name === given ? undefined : given, stamp: s.stamp, place: how === 'keep' ? 'My files' : current.place };
            if (how === 'keep') {
              maySave = true;
              $('note').hidden = true;
            }
            showFile();
            sayOpen(false);
          }
          toEditor({ type: info.prefix + ':saved', name: s.name });
          // (An export or another file of the editor's: a file of its own beside the one being edited.)
          if (!becomesDoc && how === 'new') toast('Saved "' + s.name + '" beside it');
          else if (!(isDoc && how === 'save')) toast(s.text);
          return;
        }
        if (answer.conflict) {
          const c = answer.conflict;
          let pick;
          if (c.conflict === 'changed') {
            pick = await ask('Someone else changed this file', c.text + ' Which version should stay?', [
              { key: 'cancel', text: 'Keep theirs' },
              { key: 'copy', text: 'Save mine as a copy' },
              { key: 'overwrite', text: 'Keep mine', main: true },
            ]);
          } else if (c.conflict === 'gone') {
            pick = await ask('The file isn\'t there any more', c.text, [
              { key: 'cancel', text: 'Don\'t save' },
              { key: 'copy', text: 'Save as a copy' },
              { key: 'new', text: 'Save it here again', main: true },
            ]);
          } else {
            pick = await ask('A file with this name exists', c.text + ' Replace it? The old one goes to the trash.', [
              { key: 'cancel', text: 'Don\'t save' },
              { key: 'copy', text: 'Keep both' },
              { key: 'replace', text: 'Replace it', main: true },
            ]);
          }
          if (pick === 'cancel') {
            failed = true;
            return;
          }
          how = pick;
          continue;
        }
        failed = true;
        setState();
        const pick = await ask('Not saved', answer.error, [
          { key: 'download', text: 'Download it' },
          { key: 'cancel', text: 'Close' },
          { key: 'again', text: 'Try again', main: true },
        ]);
        if (pick === 'again') continue;
        if (pick === 'download') download(target, bytes);
        return;
      }
    } finally {
      saving--;
      setState();
    }
  }

  function onMessage(e) {
    // Only the editor's frame, only on Fileflop's own address, only its own messages.
    if (e.source !== frame().contentWindow || e.origin !== ORIGIN || !info) return;
    const m = e.data;
    if (!m || typeof m !== 'object' || typeof m.type !== 'string' || !m.type.startsWith(info.prefix + ':')) return;
    switch (m.type.slice(info.prefix.length + 1)) {
      case 'ready':
        clearTimeout(startTimer);
        clearTimeout(slowTimer);
        sendFile();
        break;
      case 'save':
        queue = queue.then(() => takeSave(m)).catch(() => {
          failed = true;
          setState();
        });
        break;
      case 'dirty':
        editorDirty = m.dirty === true;
        if (editorDirty) failed = false;
        setState();
        break;
      case 'failed':
        clearTimeout(startTimer);
        clearTimeout(slowTimer);
        message(info.editor_name + ' couldn\'t start', (typeof m.error === 'string' && m.error ? m.error + ' ' : '') + 'Your browser may lack what it needs (WebGPU or WebGL2). Try another browser.', [linkButton('Back to Fileflop', '/', true)]);
        break;
      default:
        break;
    }
  }

  let startTimer = 0;
  let slowTimer = 0;

  async function start() {
    setState();
    const root = params.get('root') || '';
    const path = params.get('path') || '';
    if (!root || !path) {
      message('Nothing to open', 'Open a file from Fileflop with "Edit in", in the file\'s menu.', [linkButton('Back to Fileflop', '/', true)]);
      return;
    }
    $('name').textContent = path.split('/').pop();
    try {
      info = await getInfo(root, path);
    } catch (e) {
      if (e.signIn) {
        message('Sign in first', e.message, [linkButton('Go to Fileflop', '/', true)]);
      } else {
        message('This file can\'t be opened here', e.message, [linkButton('Back to Fileflop', '/', true)]);
      }
      return;
    }
    current = { root: info.root, path: info.path, dir: info.dir, name: info.name, stamp: info.stamp, place: info.place };
    if (info.handed && info.handed !== info.name) current.handed = info.handed;
    maySave = info.may_save;
    showFile();
    sayOpen(false);
    if (viewing) {
      $('edit').hidden = false;
      $('edit').addEventListener('click', stopViewing);
    }
    showNote();
    $('loading-text').textContent = 'Starting ' + info.editor_name;
    setState();
    window.addEventListener('message', onMessage);
    const f = frame();
    f.setAttribute('sandbox', 'allow-scripts allow-same-origin allow-downloads allow-popups allow-popups-to-escape-sandbox');
    f.setAttribute('allow', 'clipboard-read; clipboard-write; fullscreen');
    f.title = info.editor_name;
    // (`mode=view` is for an editor that knows a look-only way of showing a file; one that doesn't ignores it.)
    // (`embedded=1`: an editor that knows it leaves out its links to its own community; here it is a part of
    // Fileflop, not a product of its own.)
    const asked = { host: 'parent', author: info.author, embedded: '1' };
    if (viewing) asked.mode = 'view';
    f.src = '/editors/' + encodeURIComponent(info.editor) + '/?' + new URLSearchParams(asked);
    ahead = getBytes(info.made).then((bytes) => ({ stamp: info.stamp, bytes }), () => null);
    // (An editor not in the browser's cache yet is up to 25 MB: on a slow line that takes minutes.)
    slowTimer = setTimeout(() => {
      $('loading-text').textContent = 'Downloading ' + info.editor_name + '. Only the first time takes this long';
    }, 4000);
    startTimer = setTimeout(() => {
      message(info.editor_name + ' didn\'t start', 'It didn\'t answer within five minutes. Reload to try again; if it stays like this, an admin can check its files in the control panel, under Editors.', [
        button('Reload', true, () => location.reload()),
        linkButton('Back to Fileflop', '/'),
      ]);
    }, 300000);
  }

  window.addEventListener('beforeunload', (e) => {
    if ((editorDirty && !viewing) || saving > 0 || failed) {
      e.preventDefault();
      e.returnValue = '';
    }
  });

  start();
})();
