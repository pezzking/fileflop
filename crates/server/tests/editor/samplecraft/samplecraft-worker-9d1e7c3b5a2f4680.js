// The stand-in editor's worker: answers, to show a module worker may start from the editor's folder.
self.addEventListener('message', () => self.postMessage('ran'));
