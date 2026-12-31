'use strict';

// Hearing about a file that another process changed, without looking at it on a timer. The
// file's folder is watched, because files here are replaced (written aside, then renamed), and
// a watch on the file itself would keep following the old one.

const fs = require('fs');
const path = require('path');
const { log } = require('./files');

const signature = (file) => {
  try {
    const s = fs.statSync(file);
    return `${s.mtimeMs}:${s.size}:${s.ino}`;
  } catch {
    return 'none';
  }
};

// Calls `changed` each time the file is really different. The system may report one change
// twice, or report one that isn't; both are ignored. Returns { look, close }: `look` checks the
// file now, for the moments when missing a change would matter (a page opening, say).
function watchFile(file, changed) {
  const dir = path.dirname(file);
  const name = path.basename(file).toLowerCase();
  let last = signature(file);
  let timer = null;
  const look = () => {
    const now = signature(file);
    if (now === last) return false;
    last = now;
    changed();
    return true;
  };
  let watcher = null;
  try {
    watcher = fs.watch(dir, { persistent: false }, (_type, which) => {
      if (which && String(which).toLowerCase() !== name) return;
      // A file being written reports several changes at once: one look after them is enough.
      clearTimeout(timer);
      timer = setTimeout(look, 30);
    });
    watcher.on('error', (err) => log(`watch: ${path.basename(file)} isn't watched any more (${err.code || err.message})`));
  } catch (err) {
    log(`watch: couldn't watch ${path.basename(file)} (${err.code || err.message})`);
  }
  return {
    look,
    close() {
      clearTimeout(timer);
      if (watcher) watcher.close();
    },
  };
}

module.exports = { watchFile, signature };
