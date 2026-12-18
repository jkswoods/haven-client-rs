'use strict';
// Only files from the expected platform artifacts may appear on a release.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const version = require('../package.json').version;
const prefix = 'Haven-Client-' + version + '-';
const root = path.resolve('installers');
const publish = path.resolve('publish');
const targets = [
  ['Windows-x64','-setup.exe','Windows-x64-setup.exe','4d5a'],
  ['Windows-x64','.msi','Windows-x64.msi','d0cf11e0a1b11ae1'],
  ['macOS-universal','.dmg','macOS-universal.dmg',''],
  ['Linux-x64','.deb','Linux-amd64.deb','213c617263683e0a'],
  ['Linux-x64','.AppImage','Linux-x86_64.AppImage','7f454c46'],
];
function find(dir, end) {
  const files=fs.readdirSync(dir,{withFileTypes:true}).flatMap(entry=>{
    const item=path.join(dir,entry.name);
    if(entry.isSymbolicLink()) throw new Error('Symlink in release artifacts');
    if(entry.isDirectory()) return find(item,end);
    return entry.name.endsWith(end) && entry.isFile() ? [item] : [];
  });
  return files;
}
function collect([platform,ext,out,magic]) {
  const files = find(path.join(root,'Haven-Client-'+platform),ext);
  if(files.length!==1) throw new Error('Expected exactly one '+platform+' '+ext);
  const bytes=fs.readFileSync(files[0]);
  if(bytes.length<100000 || !bytes.subarray(0,8).toString('hex').startsWith(magic) ||
    (ext==='.dmg' && bytes.subarray(-512,-508).toString()!=='koly')) {
    throw new Error('Unexpected package format for '+out);
  }
  const name=prefix+out;
  fs.copyFileSync(files[0],path.join(publish,name));
  console.log(crypto.createHash('sha256').update(bytes).digest('hex'),name);
  return {source:files[0],name};
}
fs.mkdirSync(publish);
const bundles=targets.map(collect);
if(process.env.HAVEN_UPDATER_PUBLIC_KEY?.trim()) {
  const platforms={};
  const mac=collect(['macOS-universal','.app.tar.gz','macOS-universal.app.tar.gz','1f8b']);
  const base='https://github.com/'+process.env.GITHUB_REPOSITORY+'/releases/download/v'+version+'/';
  for(const [bundle,keys] of [[mac,['darwin-aarch64','darwin-x86_64']],[bundles[0],['windows-x86_64']],[bundles[4],['linux-x86_64']]]) {
    const signature=fs.readFileSync(bundle.source+'.sig','utf8').trim();
    if(!signature) throw new Error('Empty signature for '+bundle.name);
    fs.writeFileSync(path.join(publish,bundle.name+'.sig'),signature+'\n');
    for(const key of keys) platforms[key]={signature,url:base+bundle.name};
  }
  fs.writeFileSync(path.join(publish,'latest.json'),JSON.stringify({
    version, pub_date:new Date().toISOString(), notes:'Haven Client '+version, platforms
  },null,2)+'\n');
}
