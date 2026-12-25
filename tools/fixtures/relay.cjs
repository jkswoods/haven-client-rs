// Opt-in interoperability fixture. Uses the operator's unmodified Haven
// request handlers and mediasoup add-on. No account, service or LAN listener.
'use strict';
const readline = require('node:readline');
const path = require('node:path');
const root = path.resolve(process.env.HAVEN_RELAY_ROOT);
const ms = require(path.join(root, 'node_modules/mediasoup'));
const { MediasoupRelay } = require(path.join(root, 'src/voiceRelay/mediasoup.js'));
const register = require(path.join(root, 'src/socketHandlers/voiceRelay.js'));
const code = 'abcdef01';
const ids = [1, 2, 3];

async function run() {
  const worker = await ms.createWorker({logLevel: 'error'});
  try {
    const webRtcServer = await worker.createWebRtcServer({
      listenInfos: [{ protocol: 'udp', ip: '127.0.0.1', port: 0 }]
    });
    const relay = new MediasoupRelay({settings() { throw Error('No host discovery'); }});
    relay.workers = [{worker, webRtcServer, rooms: new Set()}];
    relay.state = 'running';
    relay.start = async () => true;
    relay.currentKind = () => 'relay';
    const state = {
      voiceRelay: relay,
      voiceUsers: new Map([[code, new Map(ids.map(id => [id, {socketId: 's' + id}]))]]),
      activeScreenSharers: new Map([[code, new Set(ids)]]),
      activeWebcamUsers: new Map([[code, new Set(ids)]])
    };
    const write = value => process.stdout.write(JSON.stringify(value) + '\n');
    const handlers = new Map();
    for (const id of ids) {
      const events = new Map();
      register({
        id: 's' + id,
        user: {id},
        on: (name, fn) => events.set(name, fn),
        to: () => ({emit: (name, data) => write([0, id, name, data])})
      }, {state});
      handlers.set(id, events);
    }
    if (process.env.HAVEN_RELAY_DEBUG) setInterval(async () => {
      for (const peer of relay.rooms.get(code)?.peers.values() || []) {
        for (const t of peer.transports.values()){
          const [info]=await t.getStats();
          console.error(peer.userId,t.appData.direction,t.iceState,t.dtlsState,info?.bytesReceived,info?.bytesSent);
        }
      }
    }, 2000).unref();
    const lines = readline.createInterface({input: process.stdin, terminal: false});
    for await (const line of lines) {
      const [seq, id, name, data] = JSON.parse(line);
      if (name === 'fixture-watch') {
        await relay.setWatching(code, 'u' + id, data.userId, data.watching);
        write([seq, {ok: true}]);
      } else {
        await handlers.get(id).get(name)(data, answer => {
          if (name === 'relay:consume' && data.fresh && answer.consumer) {
            const peer = relay.rooms.get(code).peers.get('u' + id);
            const track = peer.consumers.get(answer.consumer.id);
            if (track.paused) answer.fixturePaused = track.appData.source;
          }
          write([seq, answer]);
        });
      }
    }
  } finally {
    worker.close();
  }
}
run().catch(() => { console.error('Relay fixture failed'); process.exitCode = 1; });
