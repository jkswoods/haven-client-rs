// Loaded only by the explicit relay test. Haven normally listens on the
// LAN address. Give its media engine one ephemeral loopback socket instead.
// Keep the regular Socket.IO server, relay handlers and router in the path.
'use strict';
const path = require('node:path');
const addon = require(path.resolve('src/voiceRelay/addon.js'));
const ms = require(path.join(process.env.HAVEN_RELAY_ROOT, 'node_modules/mediasoup'));
if (ms.version !== addon.MEDIASOUP_VERSION || process.env.HOST !== '127.0.0.1') {
  throw new Error('Use Haven’s matching media engine on the local fixture.');
}
addon.loadMediasoup = () => ({
  async createWorker(options) {
    const worker = await ms.createWorker(options);
    const open = worker.createWebRtcServer.bind(worker);
    worker.createWebRtcServer = () => open({
      listenInfos: [{ protocol: 'udp', ip: '127.0.0.1', port: 0 }]
    });
    return worker;
  }
});
