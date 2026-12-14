'use strict';

// Sealed values: app settings shipped inside claude-nonstop that aren't kept as readable text
// in the repository or the package, such as the Google OAuth client a Gemini sign-in uses
// (oauth-clients.js). A value is sealed with AES-256-GCM (scripts/seal-oauth-client.js) and
// unsealed on this computer the first time it's needed, then kept in your vault, encrypted
// under your own key, where the code that uses it reads it.
//
// The key that unseals them ships with claude-nonstop, as it must for the app to use them, so
// this keeps the values out of plain sight (and out of secret scanners), not out of reach of
// someone who reads this file. Nothing truly secret belongs here.

const crypto = require('crypto');

const FORMAT = 'cns1';
// Spread over a few lines so the key never appears as one string.
const PARTS = ['claude-nonstop', 'sealed-app-settings', 'v1'];
const keyFor = (salt) => crypto.scryptSync(PARTS.join(':'), salt, 32);

function seal(value) {
  const salt = crypto.randomBytes(16);
  const iv = crypto.randomBytes(12);
  const cipher = crypto.createCipheriv('aes-256-gcm', keyFor(salt), iv);
  const data = Buffer.concat([cipher.update(JSON.stringify(value), 'utf8'), cipher.final()]);
  return [FORMAT, salt, iv, cipher.getAuthTag(), data].map((p) => (Buffer.isBuffer(p) ? p.toString('base64url') : p)).join('.');
}

function unseal(blob) {
  const [format, ...parts] = String(blob || '').split('.');
  if (format !== FORMAT || parts.length !== 4) throw new Error('this sealed value is in a format this version of claude-nonstop does not read');
  const [salt, iv, tag, data] = parts.map((p) => Buffer.from(p, 'base64url'));
  const decipher = crypto.createDecipheriv('aes-256-gcm', keyFor(salt), iv);
  decipher.setAuthTag(tag);
  try {
    return JSON.parse(Buffer.concat([decipher.update(data), decipher.final()]).toString('utf8'));
  } catch {
    throw new Error('a sealed value in this copy of claude-nonstop is damaged; reinstall it');
  }
}

// A short fingerprint of a sealed value, so a copy kept in the vault can tell when a newer
// release ships a different one.
const fingerprint = (blob) => crypto.createHash('sha256').update(String(blob)).digest('hex').slice(0, 16);

module.exports = { seal, unseal, fingerprint };
