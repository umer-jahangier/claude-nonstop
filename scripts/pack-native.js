#!/usr/bin/env node
'use strict';

// Packs the built native programs into the archive a release carries (src/native.js):
//
//   node scripts/pack-native.js <folder with the programs> <folder for the archive> [win32-x64]
//
// The archive isn't signed here. That happens on the publisher's own computer, where the release
// key is (scripts/release.js). CI builds and packs, and never sees the key.

const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');

const ROOT = path.join(__dirname, '..');
const { TARGETS, target, archiveName } = require('../src/native');

const programs = (t) => (t.startsWith('win32') ? ['claude-nonstop-notch.exe', 'claude-nonstop-app.exe'] : t.startsWith('darwin') ? ['claude-nonstop-notch', 'claude-nonstop.app'] : ['claude-nonstop-notch', 'claude-nonstop-app']);

// The licences of everything built into the programs, which each of them asks to be passed on.
function licences() {
  const r = spawnSync('cargo', ['metadata', '--format-version', '1', '--locked'], { cwd: path.join(ROOT, 'native'), encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
  if (r.error || r.status !== 0) throw new Error(`cargo metadata failed: ${(r.stderr || (r.error && r.error.message) || '').trim()}`);
  const parts = [`The notch and the app window of claude-nonstop contain the work of others:\n\nArchivo, a typeface\n${fs.readFileSync(path.join(ROOT, 'native', 'design', 'fonts', 'OFL.txt'), 'utf8')}`];
  const seen = new Map();
  for (const p of JSON.parse(r.stdout).packages.filter((x) => x.source).sort((a, b) => (a.name < b.name ? -1 : 1))) {
    const dir = path.dirname(p.manifest_path);
    const files = fs.readdirSync(dir).filter((f) => /^(licen[sc]e|copying|notice)/i.test(f) && fs.statSync(path.join(dir, f)).isFile());
    const text = files.map((f) => fs.readFileSync(path.join(dir, f), 'utf8').trim()).join('\n\n');
    // Many share the same words, which are there once.
    const before = text && seen.get(text);
    if (text && !before) seen.set(text, p.name);
    parts.push(`${p.name} ${p.version} (${p.license || 'see its files'})${before ? `\nThe same text as ${before}.` : text ? `\n\n${text}` : ''}`);
  }
  return `${parts.join(`\n\n${'-'.repeat(72)}\n\n`)}\n`;
}

function pack(from, to, t = target()) {
  const { version } = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  if (!TARGETS.includes(t)) throw new Error(`${t} isn't one of ${TARGETS.join(', ')}`);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'claude-nonstop-pack-'));
  try {
    for (const file of programs(t)) fs.cpSync(path.join(from, file), path.join(dir, file), { recursive: true });
    if (t.startsWith('linux')) fs.copyFileSync(path.join(ROOT, 'native', 'app', 'icon.png'), path.join(dir, 'claude-nonstop.png'));
    // Only a build with the free Windows tools needs this file beside it. Releases don't.
    if (fs.existsSync(path.join(from, 'WebView2Loader.dll')) && t.startsWith('win32')) fs.copyFileSync(path.join(from, 'WebView2Loader.dll'), path.join(dir, 'WebView2Loader.dll'));
    fs.copyFileSync(path.join(ROOT, 'LICENSE'), path.join(dir, 'LICENSE'));
    fs.writeFileSync(path.join(dir, 'LICENSES-THIRD-PARTY.txt'), licences());
    fs.mkdirSync(to, { recursive: true });
    const name = archiveName(version, t);
    const r = spawnSync('tar', ['-czf', name, ...fs.readdirSync(dir)], { cwd: dir, encoding: 'utf8' });
    if (r.error || r.status !== 0) throw new Error(`tar failed: ${r.stderr}`);
    fs.copyFileSync(path.join(dir, name), path.join(to, name));
    return path.join(to, name);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

if (require.main === module) {
  const [from, to, t] = process.argv.slice(2);
  if (!from || !to) {
    process.stderr.write('usage: node scripts/pack-native.js <folder with the programs> <folder for the archive> [computer]\n');
    process.exit(2);
  }
  try {
    const file = pack(path.resolve(from), path.resolve(to), t || undefined);
    process.stdout.write(`${file}  ${(fs.statSync(file).size / 1024 / 1024).toFixed(2)} MB\n`);
  } catch (err) {
    process.stderr.write(`pack-native: ${err.message}\n`);
    process.exit(1);
  }
}

module.exports = { pack };
