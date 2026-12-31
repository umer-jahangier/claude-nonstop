'use strict';

// What the gateway otherwise knows only while it runs: today's counts and the last events, which
// lines rest and until when, what a model refused, the lists of models. Written down when it
// stops, read when it starts. No request, answer, prompt or key is ever part of it.

const fs = require('fs');
const path = require('path');
const paths = require('./paths');
const { readJson, writeJson, log } = require('./files');

const FILE = path.join(paths.HOME, 'memory.json');
const PARTS = ['events', 'gateway', 'chatgpt-models', 'google-auth', 'due'];

function save() {
  const out = { v: 1, at: Date.now() };
  for (const name of PARTS) out[name] = require(`./${name}`).remember();
  try {
    writeJson(FILE, out);
  } catch (err) {
    log(`memory: couldn't write it down: ${err.message}`);
  }
}

function load() {
  const kept = readJson(FILE, null);
  // Read once: after a crash, old numbers would be worse than none.
  fs.rmSync(FILE, { force: true });
  if (!kept || kept.v !== 1) return false;
  for (const name of PARTS) {
    try {
      if (kept[name]) require(`./${name}`).recall(kept[name]);
    } catch (err) {
      log(`memory: ${name}: ${err.message}`);
    }
  }
  return true;
}

module.exports = { FILE, save, load };
