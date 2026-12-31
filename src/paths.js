'use strict';

const fs = require('fs');
const os = require('os');
const path = require('path');

// Everything claude-nonstop keeps lives in one folder: the encrypted vault, settings,
// non-secret state, extra account profiles, and (with the installers) the app itself.
const HOME = process.env.CLAUDE_NONSTOP_HOME || path.join(os.homedir(), '.claude-nonstop');

const APP_SCRIPT = path.resolve(__dirname, '..', 'bin', 'claude-nonstop.js');

// Whether this copy was set up by the installer, and so updates and removes itself. Links are
// followed first: Node names a script by its real place, and the home folder may be a link.
const real = (p) => {
  try {
    return fs.realpathSync(p);
  } catch {
    return p;
  }
};
const installed = () => real(APP_SCRIPT).startsWith(real(path.join(HOME, 'app')) + path.sep);

module.exports = {
  HOME,
  installed,
  APP_SCRIPT,
  VAULT: path.join(HOME, 'vault.json'),
  KEYSTORE: path.join(HOME, 'keystore.json'),
  MASTER_KEY_FILE: path.join(HOME, 'master.key'),
  MASTER_DPAPI_FILE: path.join(HOME, 'master.dpapi'),
  CONFIG: path.join(HOME, 'config.json'),
  STATE: path.join(HOME, 'state.json'),
  SERVER: path.join(HOME, 'server.json'),
  NOTCH: path.join(HOME, 'notch.json'), // where the notch finds the gateway, and its token
  SSH_STATUS: path.join(HOME, 'ssh-tunnels.json'), // written by the gateway, read by `ssh`
  PROFILES: path.join(HOME, 'profiles'),
  LOG: path.join(HOME, 'claude-nonstop.log'),
  GATEWAY_LOG: path.join(HOME, 'gateway.log'),
  DESKTOP_CONFIG: path.join(HOME, 'claude-desktop-gateway.json'),
};
