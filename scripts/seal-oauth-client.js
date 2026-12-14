#!/usr/bin/env node
'use strict';

// Seals an OAuth client (id and secret) into src/oauth-clients.js, so the release carries it
// without either value written out as text (see src/sealed.js):
//
//   node scripts/seal-oauth-client.js antigravity --from-antigravity
//   GOOGLE_CLIENT_ID=… GOOGLE_CLIENT_SECRET=… node scripts/seal-oauth-client.js antigravity
//
// --from-antigravity reads the client from the Antigravity app installed on this computer
// (macOS: /Applications; elsewhere pass --app <path to its resources/app folder>). Run it
// when Google changes the client, then commit src/oauth-clients.js. Installed copies pick up
// the new one by themselves on their next sign-in.

const fs = require('fs');
const path = require('path');
const { seal, unseal } = require('../src/sealed');

const FILE = path.join(__dirname, '..', 'src', 'oauth-clients.js');
const fail = (message) => {
  process.stderr.write(`seal-oauth-client: ${message}\n`);
  process.exit(1);
};

function fromAntigravity(appDir) {
  const candidates = appDir
    ? [appDir]
    : ['/Applications/Antigravity IDE.app/Contents/Resources/app', '/Applications/Antigravity.app/Contents/Resources/app'];
  for (const dir of candidates) {
    const main = path.join(dir, 'out', 'main.js');
    if (!fs.existsSync(main)) continue;
    const text = fs.readFileSync(main, 'utf8');
    // The client in Antigravity's cloudCode/common/oauthClient.js: the first id and secret pair.
    const start = text.indexOf('cloudCode/common/oauthClient.js');
    const near = start >= 0 ? text.slice(start, start + 2000) : text;
    const id = (near.match(/"([\w-]+\.apps\.googleusercontent\.com)"/) || [])[1];
    const secret = (near.match(/"(GOCSPX-[\w-]+)"/) || [])[1];
    if (id && secret) return { id, secret };
  }
  return null;
}

function write(name, blob) {
  let clients = {};
  try {
    delete require.cache[FILE];
    clients = { ...require(FILE) };
  } catch {}
  clients[name] = blob;
  const lines = Object.entries(clients).map(([k, v]) => `  ${JSON.stringify(k)}: '${v}',`);
  fs.writeFileSync(FILE, `'use strict';

// OAuth clients claude-nonstop signs in with, sealed (src/sealed.js) so neither the id nor the
// secret is written out here. Made by scripts/seal-oauth-client.js; don't edit by hand.
//   antigravity  Google sign-in for Gemini accounts, as Antigravity signs in (google-auth.js)

module.exports = {
${lines.join('\n')}
};
`);
}

const argv = process.argv.slice(2);
const name = argv[0];
if (!name || name.startsWith('--')) fail('usage: node scripts/seal-oauth-client.js <name> [--from-antigravity [--app <dir>]]');
const appIdx = argv.indexOf('--app');
const client = argv.includes('--from-antigravity')
  ? fromAntigravity(appIdx >= 0 ? argv[appIdx + 1] : null)
  : process.env.GOOGLE_CLIENT_ID && process.env.GOOGLE_CLIENT_SECRET
    ? { id: process.env.GOOGLE_CLIENT_ID, secret: process.env.GOOGLE_CLIENT_SECRET }
    : null;
if (!client) fail('no client found: pass --from-antigravity with Antigravity installed, or set GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET');
const blob = seal(client);
const back = unseal(blob);
if (back.id !== client.id || back.secret !== client.secret) fail('sealing did not round-trip');
write(name, blob);
process.stdout.write(`sealed the ${name} client (${client.id.slice(0, 6)}…) into src/oauth-clients.js\n`);
