'use strict';
// The signing key is consumed by Tauri directly and never written to the app config.
const fs = require('node:fs');
const pubkey = process.env.HAVEN_UPDATER_PUBLIC_KEY?.trim() || '';
const hasPrivateKey = Boolean(process.env.TAURI_SIGNING_PRIVATE_KEY?.trim());
if (Boolean(pubkey) !== hasPrivateKey) {
  throw new Error('Configure both updater keys or leave both unset for an unsigned release.');
}
const patch = {bundle:{createUpdaterArtifacts:hasPrivateKey}};
if (pubkey) patch.plugins = {updater:{pubkey}};
fs.mkdirSync('target',{recursive:true});
fs.writeFileSync('target/release-config.json',JSON.stringify(patch));
console.log(hasPrivateKey ? 'Updater signing enabled.' : 'Update channel disabled.');
