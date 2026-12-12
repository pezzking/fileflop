// Starts Fileflop's page: loads the WebAssembly and hands it the canvas.
import init, { WebHandle } from "./fileflop_web.js";

const loading = document.getElementById("loading");
const say = (text) => { document.getElementById("loading-text").textContent = text; loading.style.display = "flex"; };

// Where files dragged in from the computer are held, so they can be dropped onto one folder.
// (The browser tells nobody else where the pointer is during such a drag.)
for (const kind of ["dragover", "drop"]) {
  window.addEventListener(kind, (e) => { window.fileflopDragAt = [e.clientX, e.clientY]; }, true);
}

// In an open pad Ctrl+F (Cmd+F on a Mac) is Fileflop's own find: the browser's stays shut. The key
// still reaches the page.
window.addEventListener("keydown", (e) => {
  if (window.fileflopOwnFind && (e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "f") e.preventDefault();
}, true);

try {
  await init();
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
