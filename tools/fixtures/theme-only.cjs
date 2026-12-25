// Only the dedicated integration test loads this adapter. Keep the production
// routes, updater, checksums, blocklist and recovery logic. Feed the updater
// fixture bytes via its own test hook and isolate both installation directories.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
if (process.env.NODE_ENV !== 'test' || process.env.HOST !== '127.0.0.1' ||
    !path.isAbsolute(process.env.HAVEN_DATA_DIR || '')) {
  throw new Error('This test needs an isolated loopback server.');
}
const updater = require(path.resolve('src/extensionUpdates.js'));
const create = updater.createExtensionUpdater;
const repo = 'example/room-colours', id = 'example.room-colours';
const asset = 'Lake.theme.css';
const base = 'https://api.github.com/repos/' + repo + '/releases';
const responses = new Map();
const encode = value => Buffer.from(JSON.stringify(value));
const theme = version => Buffer.from(`/**
 * @id ${id}
 * @version ${version}
 * @update-repo ${repo}
 */
:root { --bg-primary: #152230; }
`);
const releases = ['1.2.0', '1.1.0'].map((version, i) => {
  const body = theme(version);
  const release = {
    id: 100 + i, immutable: true, tag_name: 'v' + version, body: 'New lake colours.',
    assets: [
      { id: 200 + i, name: 'haven-release.json', state: 'uploaded' },
      { id: 300 + i, name: asset, state: 'uploaded' },
    ],
  };
  const extension = {
    id, asset, version, type: 'theme', requires: { haven: '^4.33.0' },
    sha256: crypto.createHash('sha256').update(body).digest('hex'),
  };
  responses.set(base + '/' + release.id, encode(release));
  responses.set(base + '/assets/' + (200 + i), encode({ schemaVersion: 1, extensions: [extension] }));
  responses.set(base + '/assets/' + (300 + i), body);
  return release;
});
responses.set(base + '?per_page=100&page=1', encode(releases));
responses.set('https://haven-app.com/blocklist.json', encode({
  schemaVersion: 1, updatedAt: new Date().toISOString(),
  blocked: [{ repo, id, versions: ['1.2.0'], reason: 'Withheld by the local fixture' }],
}));

updater.createExtensionUpdater = ({ havenVersion }) => {
  const root = fs.mkdtempSync(path.join(process.env.HAVEN_DATA_DIR, 'updater-test-'));
  const dirs = { plugin: path.join(root, 'plugins'), theme: path.join(root, 'themes') };
  for (const dir of Object.values(dirs)) fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dirs.theme, asset), theme('1.0.0'), { flag: 'wx' });
  return create({
    dirs, havenVersion, stateDir: path.join(root, 'state'),
    async fetchBytes(url, limit) {
      const bytes = responses.get(url);
      if (!bytes || bytes.length > limit) throw new Error('Unexpected test request');
      return bytes;
    },
  });
};
