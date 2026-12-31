#!/usr/bin/env node
'use strict';

// Publishes a release that installed copies will accept (src/update.js):
//
//   node scripts/release.js 1.16.2 --notes "What changed"
//   node scripts/release.js 1.16.2 --notes-file notes.md
//
// Push first, and wait until CI has built and tested that commit: the notch and the app window
// are taken from there. This script downloads them, signs them here and attaches them. With
// --native <folder> it takes archives you already have, and with --no-native it goes without:
// people then keep the ones they have, and a new installation opens the page in the browser.
//
// --check builds and signs everything, says where it is, and publishes nothing.
//
// It checks the working tree is clean and package.json says that version, tags the
// current commit v<version> and pushes main and the tag, builds the tarball with
// `git archive`, signs "claude-nonstop <version>" and the tarball's SHA-256 with the
// release key, and creates the GitHub release with the tarball and signature attached.
//
// The key lives outside the repository, in ~/.config/claude-nonstop/release-signing-key.pem
// (or the file CLAUDE_NONSTOP_SIGNING_KEY names); pass --recovery to sign with
// release-recovery-key.pem instead. Never commit either.

const fs = require('fs');
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { spawnSync } = require('child_process');
const { signedText, assetName, verifySignature, signedByUs, sha256File } = require('../src/update');
const native = require('../src/native');

const ROOT = path.join(__dirname, '..');
const run = (cmd, args, opts = {}) => {
  const r = spawnSync(cmd, args, { cwd: ROOT, encoding: 'utf8', ...opts });
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} failed: ${(r.stderr || r.stdout || '').trim()}`);
  return (r.stdout || '').trim();
};
const fail = (message) => {
  process.stderr.write(`release: ${message}\n`);
  process.exit(1);
};

// The archives CI built from exactly this commit.
function fromCI(dir) {
  const commit = run('git', ['rev-parse', 'HEAD']);
  const runs = JSON.parse(run('gh', ['run', 'list', '--workflow', 'ci.yml', '--commit', commit, '--status', 'success', '--json', 'databaseId', '--limit', '1']));
  if (!runs.length) fail(`CI hasn't finished for ${commit.slice(0, 7)}. Push it, wait until every check is green, then run this again`);
  const folder = path.join(dir, 'native');
  run('gh', ['run', 'download', String(runs[0].databaseId), '--pattern', 'claude-nonstop-native-*', '--dir', folder]);
  return folder;
}

function main(argv) {
  const version = argv[0];
  if (!version || !/^\d+\.\d+\.\d+$/.test(version)) fail('usage: node scripts/release.js <version> --notes "..." | --notes-file <file> [--native <folder> | --no-native] [--recovery]');
  const opt = (name) => {
    const i = argv.indexOf(name);
    return i >= 0 ? argv[i + 1] : undefined;
  };
  const notes = opt('--notes-file') ? fs.readFileSync(opt('--notes-file'), 'utf8') : opt('--notes');
  if (!notes) fail('give release notes with --notes or --notes-file');

  const keyFile = process.env.CLAUDE_NONSTOP_SIGNING_KEY ||
    path.join(os.homedir(), '.config', 'claude-nonstop', argv.includes('--recovery') ? 'release-recovery-key.pem' : 'release-signing-key.pem');
  if (!fs.existsSync(keyFile)) fail(`no signing key at ${keyFile}`);
  const key = crypto.createPrivateKey(fs.readFileSync(keyFile));

  if (run('git', ['status', '--porcelain'])) fail('the working tree has uncommitted changes');
  const pkgVersion = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8')).version;
  if (pkgVersion !== version) fail(`package.json says ${pkgVersion}, not ${version}`);
  const tag = `v${version}`;

  // Build and sign before anything is published, so a bad key stops the release early.
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'claude-nonstop-release-'));
  const tarball = path.join(dir, assetName(version));
  run('git', ['archive', '--format=tar.gz', `--prefix=claude-nonstop-${version}/`, '-o', tarball, 'HEAD']);
  const digest = crypto.createHash('sha256').update(fs.readFileSync(tarball)).digest('hex');
  const signature = crypto.sign(null, Buffer.from(signedText(version, digest)), key).toString('base64');
  if (!verifySignature(version, digest, signature)) fail("that key isn't one the updater trusts (src/update.js RELEASE_KEYS)");
  fs.writeFileSync(`${tarball}.sig`, `${signature}\n`);
  const attached = [tarball, `${tarball}.sig`];

  if (!argv.includes('--no-native')) {
    const folder = opt('--native') || fromCI(dir);
    for (const target of native.TARGETS) {
      const name = native.archiveName(version, target);
      const built = [path.join(folder, name), path.join(folder, name.replace('.tar.gz', ''), name)].find((f) => fs.existsSync(f));
      if (!built) fail(`${name} is missing in ${folder}. Every kind of computer needs its own, or say --no-native`);
      const file = path.join(dir, name);
      if (built !== file) fs.copyFileSync(built, file);
      const text = native.signedText(version, target, sha256File(file));
      const sig = crypto.sign(null, Buffer.from(text), key).toString('base64');
      if (!signedByUs(text, sig)) fail("that key isn't one the updater trusts (src/update.js RELEASE_KEYS)");
      fs.writeFileSync(`${file}.sig`, `${sig}\n`);
      attached.push(file, `${file}.sig`);
    }
  }
  if (argv.includes('--check')) {
    process.stdout.write(`${attached.join('\n')}\nNothing was published.\n`);
    return;
  }

  if (!run('git', ['tag', '-l', tag])) run('git', ['tag', '-a', tag, '-m', `claude-nonstop ${version}`]);
  run('git', ['push', 'origin', 'HEAD:main']);
  run('git', ['push', 'origin', tag]);
  const notesFile = path.join(dir, 'notes.md');
  fs.writeFileSync(notesFile, notes);
  const url = run('gh', ['release', 'create', tag, ...attached, '--title', `claude-nonstop ${version}`, '--latest', '--notes-file', notesFile]);
  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(`${url}\nsha256 ${digest}\n`);
}

try {
  main(process.argv.slice(2));
} catch (err) {
  fail(err.message);
}
