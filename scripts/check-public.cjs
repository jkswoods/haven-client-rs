'use strict';
// A guard against accidental inclusion of local state. Review the actual diff too.
const fs = require('node:fs');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const assert = require('node:assert/strict');
process.chdir(path.resolve(__dirname,'..'));

const cfg = require('../tauri.conf.json');
const pkg = require('../package.json');
const lock = require('../package-lock.json');
const manifest = fs.readFileSync('Cargo.toml','utf8');
const cargoLock = fs.readFileSync('Cargo.lock','utf8');
const version = /^version\s*=\s*"([^"]+)"/m.exec(manifest)?.[1];
assert.equal(/name = "haven-client-rs"\r?\nversion = "([^"]+)"/.exec(cargoLock)?.[1],version,'Cargo lock version differs');
assert.equal(cfg.version,version,'Cargo and app versions disagree');
assert.equal(pkg.version,version,'npm and app versions disagree');
assert.equal(lock.version,version,'npm lock version differs');
if (process.argv[2]) assert.equal(process.argv[2],'v'+version,'Tag must match the app version');
assert.deepEqual(cfg.app.windows,[]);
assert.deepEqual(cfg.app.security.capabilities,['manager']);
assert.deepEqual(cfg.plugins.updater,{endpoints:[],pubkey:''});
assert.deepEqual(require('../capabilities/manager.json').webviews,['manager']);
assert(!/https?:\/\/(?!www\.w3\.org\/)/i.test(fs.readFileSync('ui/index.html','utf8').replace('placeholder="https://"','')),
  'The connection manager must use local assets and start with a blank address');

const errors=[];
let files;
if (fs.existsSync('.git')) {
  files = execFileSync('git',['ls-files','-z','--cached','--others','--exclude-standard'],{encoding:'utf8'}).split('\0').filter(Boolean);
} else {
  // The source ZIP has no Git data. Check the same files before the first build.
  const walk = dir => fs.readdirSync(dir,{withFileTypes:true}).flatMap(entry=>{
    if (['target','gen','node_modules','.git','artifacts','test-results','installers','publish'].includes(entry.name)) return [];
    const file=path.posix.join(dir,entry.name);
    return entry.isDirectory()?walk(file):[file];
  });
  files = walk('.');
}
for (const file of files) {
  if (!fs.existsSync(file) || fs.lstatSync(file).isSymbolicLink()) {
    errors.push(file+' is missing or is a symlink');
    continue;
  }
  if (/(^|\/)(\.env(?:\..*)?|local-server|connections\.json|profiles?|cookies|node_modules|gen|target|credentials|\.cache|\.DS_Store)(\/|$)|\.(?:key|pem|pfx|p12|crt|db|sqlite\d*|log|token|bak|zip|dmg|exe|dll|msi|deb|tgz|appimage)$/i.test(file)) {
    errors.push(file+' looks like runtime data or a build artifact');
  }
  const text=fs.readFileSync(file).toString('utf8');
  const privateValue = /-----BEGIN (?:RSA |OPENSSH |EC )?PRIVATE KEY-----|\b(?:ghp_|github_pat_|sk_live_)[\w-]{16,}|\bAKIA[A-Z0-9]{16}\b|https?:\/\/[^\s/@]+:[^\s/@]+@|\/(?:Users|home)\/[\w.-]+\/|[a-z]:\\Users\\[^\\\s]+\\/i;
  if (privateValue.test(text)) errors.push(file+' may contain a local path or a credential');
  // Check actual application code, including ASCII strings in local assets.
  if ((/^(?:ui|src|icons|capabilities|permissions)\//.test(file) && !file.endsWith('-OFL.txt')) || file==='tauri.conf.json') {
    const body=text.split('#[cfg(test)]')[0];
    for(const match of body.matchAll(/https?:\/\/([a-z0-9][a-z0-9.-]*)/gi)) {
      const allowed=['github.com','www.w3.org','schema.tauri.app','ipc.localhost','localhost','127.0.0.1'];
      if (!allowed.includes(match[1])) errors.push(file+' has an unexpected embedded host');
    }
    if (/\b(?:10(?:\.\d+){3}|192\.168(?:\.\d+){2}|172\.(?:1[6-9]|2\d|3[01])(?:\.\d+){2})\b/.test(body)) {
      errors.push(file+' may contain a private network address');
    }
  }
}
if(errors.length) throw new Error(errors.join('\n'));
console.log('PASS · versions, empty defaults, local assets and '+files.length+' source paths.');
