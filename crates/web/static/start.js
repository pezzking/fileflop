// Starts Fileflop's page: loads the WebAssembly and hands it the canvas.

// This version's mark ("?v=…", put in the page by the server). The script and the WebAssembly are asked for with
// it, so a browser or a proxy that kept the script of an older version never brings it together with a newer
// WebAssembly (they only work as a pair).
const VERSION = new URL(import.meta.url).search;

const loading = document.getElementById("loading");
const say = (text) => { document.getElementById("loading-text").textContent = text; loading.style.display = "flex"; };

// Where files dragged in from the computer are held, so they can be dropped onto one folder.
// (The browser tells nobody else where the pointer is during such a drag.)
for (const kind of ["dragover", "drop"]) {
  window.addEventListener(kind, (e) => { window.fileflopDragAt = [e.clientX, e.clientY]; }, true);
}

// A folder dragged in from the computer: the browser hands the page only the folder itself, not what is in
// it. So a drop that holds a folder is read here (every file with its path, "Trip/Day 1/a.jpg") and handed
// to the page (window.fileflopFolderDropped, set by the page) as it is found: at once with nothing (the card
// says the folder is being read), then what was found every fifth of a second, which the page starts sending,
// and last with how many things couldn't be read. The page's own handling of the drop is skipped, so nothing
// is uploaded twice. A drop of files only is left to the page.
let drops = 0;
window.addEventListener("drop", (e) => {
  const items = e.dataTransfer ? Array.from(e.dataTransfer.items || []) : [];
  const entries = items.filter((i) => i.kind === "file" && i.webkitGetAsEntry).map((i) => i.webkitGetAsEntry()).filter(Boolean);
  if (!entries.some((en) => en.isDirectory) || typeof window.fileflopFolderDropped !== "function") return;
  e.preventDefault();
  e.stopImmediatePropagation();
  // (The page was shown files hovering; it never sees this drop, so it is told they left.)
  const canvas = document.getElementById("fileflop");
  if (canvas) canvas.dispatchEvent(new DragEvent("dragleave", { bubbles: true }));
  const drop = ++drops;
  const top = entries.find((en) => en.isDirectory).name;
  let [paths, files, unread, told] = [[], [], 0, 0];
  const tell = (last) => {
    window.fileflopFolderDropped(drop, top, paths, files, last ? unread : 0, last);
    [paths, files, told] = [[], [], Date.now()];
  };
  const file = (entry) => new Promise((ok, no) => entry.file(ok, no));
  const read = async (entry, under) => {
    if (entry.isFile) {
      try {
        const f = await file(entry);
        paths.push(under + entry.name);
        files.push(f);
      } catch (_) { unread += 1; }
      return;
    }
    if (!entry.isDirectory) return;
    const here = under + entry.name + "/";
    const reader = entry.createReader();
    const folders = [];
    for (;;) {
      let some;
      try { some = await new Promise((ok, no) => reader.readEntries(ok, no)); } catch (_) { unread += 1; break; }
      if (!some.length) break;
      // (The files of each part the browser hands over are asked for together: one at a time is slow.)
      const got = await Promise.all(some.filter((f) => f.isFile).map((f) => file(f).then((x) => [here + f.name, x], () => null)));
      for (const g of got) {
        if (g) { paths.push(g[0]); files.push(g[1]); } else unread += 1;
      }
      folders.push(...some.filter((d) => d.isDirectory));
      if (Date.now() - told > 200) tell(false);
    }
    for (const inside of folders) await read(inside, here);
  };
  tell(false);
  (async () => {
    for (const entry of entries) await read(entry, "");
    tell(true);
  })();
}, true);

// In an open pad, the text editor and a text file looked at, Ctrl+F (Cmd+F on a Mac) and F3 are Fileflop's
// own find: the browser's stays shut. The key still reaches the page.
window.addEventListener("keydown", (e) => {
  if (!window.fileflopOwnFind) return;
  if (((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "f") || e.key === "F3") e.preventDefault();
}, true);

// A picture (or another file) pasted into an open pad: handed to the page (window.fileflopFilesPasted), which
// keeps it in the person's files and puts its path in the pad. Only while the page takes it
// (window.fileflopTakesPaste), and only when the clipboard holds no text: a paste of text goes on as usual.
window.addEventListener("paste", (e) => {
  if (!window.fileflopTakesPaste || typeof window.fileflopFilesPasted !== "function" || !e.clipboardData) return;
  const data = e.clipboardData;
  if (Array.from(data.types || []).includes("text/plain")) return;
  const files = Array.from(data.items || []).filter((i) => i.kind === "file").map((i) => i.getAsFile()).filter(Boolean);
  if (!files.length) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  window.fileflopFilesPasted(files);
}, true);

// Copying a text that is known only after the click (a sharing link the server makes first): the clipboard is
// promised during the click itself, as Safari wants, and filled when the text comes (fileflopCopyNow(text), or
// null: nothing is copied). When the promise isn't taken, the text is written the usual way when it comes.
let copySoon = null;
window.fileflopCopySoon = () => {
  if (copySoon) copySoon.refuse(new Error("replaced"));
  copySoon = null;
  if (!window.ClipboardItem || !navigator.clipboard || !navigator.clipboard.write) return false;
  let give, refuse;
  const text = new Promise((res, rej) => { give = res; refuse = rej; });
  text.catch(() => {});
  try {
    const item = new ClipboardItem({ "text/plain": text.then((t) => new Blob([t], { type: "text/plain" })) });
    copySoon = { give, refuse, written: navigator.clipboard.write([item]).then(() => true, () => false) };
    return true;
  } catch (e) {
    return false;
  }
};
window.fileflopCopyNow = (t) => {
  const c = copySoon;
  copySoon = null;
  if (!c) return;
  if (t === null) return c.refuse(new Error("nothing to copy"));
  c.give(t);
  c.written.then((ok) => { if (!ok && navigator.clipboard) navigator.clipboard.writeText(t).catch(() => {}); });
};

// Uploads go with XMLHttpRequest, which (unlike fetch) tells how much has been sent. Called by the page
// (net.rs, send_with_progress): progress(bytes sent), done(status, answer); status 0: the server couldn't be
// reached. The request's stop() ends it, and nothing is called after.
window.fileflopSend = (url, header, value, body, progress, done) => {
  const x = new XMLHttpRequest();
  let over = false;
  const end = (status, text) => { if (!over) { over = true; done(status, text); } };
  x.open("POST", url);
  x.setRequestHeader(header, value);
  x.responseType = "text";
  x.upload.onprogress = (e) => { if (!over) progress(e.loaded); };
  x.onload = () => end(x.status, x.responseText);
  x.onerror = () => end(0, "");
  x.onabort = () => end(0, "");
  x.stop = () => { over = true; x.abort(); };
  x.send(body);
  return x;
};

// A picture the server drew (a thumbnail or a preview, PNG or JPEG: `type` is its content type), read by the
// browser's own decoder, which works away from the page's thread, instead of by the page's code. Called by the
// page (net.rs, browser_decode); gives [width, height, RGBA bytes not premultiplied], or null when the browser
// can't, and the page reads it itself.
window.fileflopDecode = async (bytes, type) => {
  if (typeof createImageBitmap !== "function") return null;
  try {
    const bitmap = await createImageBitmap(new Blob([bytes], { type }), { premultiplyAlpha: "none", colorSpaceConversion: "none" });
    const [w, h] = [bitmap.width, bitmap.height];
    const canvas = typeof OffscreenCanvas === "function" ? new OffscreenCanvas(w, h) : Object.assign(document.createElement("canvas"), { width: w, height: h });
    const g = canvas.getContext("2d", { willReadFrequently: true });
    g.drawImage(bitmap, 0, 0);
    bitmap.close();
    const data = g.getImageData(0, 0, w, h).data;
    return [w, h, new Uint8Array(data.buffer, data.byteOffset, data.byteLength)];
  } catch (_) {
    return null;
  }
};

// The editors ("Edit in …") are big programs, up to 25 MB on the line: they are fetched into the browser's cache
// once Fileflop's own page is up, one at a time, so opening a file later starts its editor at once. Their names
// change with their contents, so what is in the cache already isn't asked of the server again. Called by the page
// (net.rs, fetch_editors) with the editors' folders. Opening an editor comes first: any other download stops for
// a while (net.rs, editor_opened). Nothing is fetched ahead where the person asked their browser to save data.
{
  const PAUSE = 60000;
  let folders = null;
  let now = null;
  let resting = 0;
  const last = () => { try { return localStorage.getItem("fileflop-last-editor") || ""; } catch (_) { return ""; } };

  const fetchOne = async (address, signal) => {
    const asked = { credentials: "same-origin", mode: "same-origin", signal };
    try {
      const kept = await fetch(address, { ...asked, cache: "only-if-cached" });
      if (kept.ok) {
        await kept.body.cancel();
        return;
      }
    } catch (_) {
      if (signal.aborted) return;
    }
    const r = await fetch(address, { ...asked, priority: "low" });
    if (!r.ok) throw new Error(String(r.status));
    // (Read to the end, which puts it in the cache, and kept nowhere else.)
    const reader = r.body.getReader();
    while (!(await reader.read()).done);
  };

  const run = async () => {
    if (now || !folders) return;
    // (The one opened last first, then those for letters and PDFs, which are opened most.)
    const rank = (f) => [last(), "wordcraft", "pdfcraft", f].indexOf(f);
    for (const folder of [...folders].sort((a, b) => rank(a) - rank(b))) {
      if (Date.now() < resting) break;
      now = { folder, stop: new AbortController() };
      const signal = now.stop.signal;
      try {
        const base = new URL("/editors/" + folder + "/", location.origin);
        const page = await fetch(base, { credentials: "same-origin", signal });
        if (!page.ok) continue;
        const links = new DOMParser().parseFromString(await page.text(), "text/html").querySelectorAll('link[rel="preload"], link[rel="modulepreload"]');
        for (const link of links) {
          const address = new URL(link.getAttribute("href"), base);
          if (address.href.startsWith(base.href)) await fetchOne(address, signal);
        }
      } catch (_) { /* (Stopped, or not reached: the editor fetches it when it is opened.) */ }
    }
    now = null;
  };

  window.fileflopFetchEditors = (list) => {
    if (folders || (navigator.connection && navigator.connection.saveData)) return;
    folders = list;
    setTimeout(run, 2000);
  };

  window.fileflopEditorOpened = (folder) => {
    try { localStorage.setItem("fileflop-last-editor", folder); } catch (_) { /* (only the order) */ }
    if (now && now.folder === folder) return;
    resting = Date.now() + PAUSE;
    if (now) now.stop.abort();
    setTimeout(run, PAUSE + 100);
  };
}

// The file this page has open (`said`, JSON from the page: net.rs, holds_open) is told to the server, so others who
// may see the file see who is in it. Repeated here and not by the page's own drawing, which rests while the tab is
// in the background. Looking through pictures quickly tells nothing: a file has to stay open a second.
{
  let body = "";
  let header = "";
  let me = "";
  let wait = 0;
  let told = false;
  const tell = (text, last) => {
    fetch("/api/open", { method: "POST", credentials: "same-origin", keepalive: last, headers: { [header]: me, "Content-Type": "application/json" }, body: text }).catch(() => {});
  };
  const holds = () => body && JSON.parse(body).path;
  const again = () => {
    if (holds()) { told = true; tell(body, false); }
    else if (told) { told = false; tell("{}", false); }
  };
  window.fileflopHoldsOpen = (said, name, page) => {
    [body, header, me] = [said, name, page];
    clearTimeout(wait);
    wait = setTimeout(again, holds() ? 1000 : 0);
  };
  setInterval(() => { if (told) again(); }, 20000);
  document.addEventListener("visibilitychange", () => { if (told && !document.hidden) again(); });
  window.addEventListener("pagehide", () => { if (told) tell("{}", true); });
  window.addEventListener("pageshow", (e) => { if (e.persisted && told) again(); });
}

// Every place has an address after "#" (plan 052, address.rs): the page says where it is (fileflopAddress: a new
// entry, or the one shown changed), and the browser's back and forward, or an address typed into this tab, are
// handed back to it (window.fileflopWentTo, set by the page). What follows "#" never goes to the server. Through a
// sign-in at the organisation's provider it is kept in this tab's sessionStorage, for ten minutes, and put back.
{
  const KEPT = "fileflop-address";
  try {
    const kept = JSON.parse(sessionStorage.getItem(KEPT) || "null");
    sessionStorage.removeItem(KEPT);
    if (kept && typeof kept.hash === "string" && kept.hash.startsWith("#/") && kept.hash.length <= 2001
        && Date.now() - kept.at < 600000 && !location.hash) {
      history.replaceState(history.state, "", location.pathname + location.search + kept.hash);
    }
  } catch (_) { /* (only where the page opens) */ }
  window.fileflopKeepAddress = () => {
    try {
      if (location.hash.startsWith("#/")) sessionStorage.setItem(KEPT, JSON.stringify({ hash: location.hash, at: Date.now() }));
    } catch (_) { /* (the page opens at the top) */ }
  };
  window.fileflopAddress = (hash, push) => {
    if (location.hash === hash) return;
    if (push) history.pushState(null, "", hash);
    else history.replaceState(null, "", hash);
  };
  window.fileflopForgetAddress = () => history.replaceState(null, "", location.pathname + location.search);
  window.addEventListener("popstate", () => {
    if (typeof window.fileflopWentTo === "function") window.fileflopWentTo(location.hash);
  });
}

// While an upload is on its way (the page sets the flag), leaving or reloading the page asks first.
window.addEventListener("beforeunload", (e) => {
  if (window.fileflopUploading) { e.preventDefault(); e.returnValue = ""; }
});

try {
  const { default: init, WebHandle } = await import("./fileflop_web.js" + VERSION);
  await init({ module_or_path: new URL("./fileflop_web_bg.wasm" + VERSION, import.meta.url) });
  const handle = new WebHandle();
  await handle.start(document.getElementById("fileflop"));
  loading.style.display = "none";
  // When the page stops because of a fault, say so instead of showing a frozen picture.
  setInterval(() => {
    const message = handle.panic_message();
    if (message) say("Fileflop stopped because of a fault. Reload the page to go on. (" + message + ")");
  }, 2000);
} catch (e) {
  say("Fileflop couldn't start in this browser. It needs WebGL and WebAssembly. (" + e + ")");
}
