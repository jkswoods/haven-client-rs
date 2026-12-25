// Safety net for accidental outbound TCP from a trusted local test server.
// This is a fixture guard, not a security boundary for unknown Node code.
const net = require('node:net');
const local = new Set(['127.0.0.1', 'localhost', '::1']);
const connect = net.Socket.prototype.connect;
net.Socket.prototype.connect = function (...args) {
  const request = Array.isArray(args[0]) ? args[0][0] : args[0];
  const host = typeof request === 'object' ? request?.host : args[1];
  if (typeof host === 'string' && !local.has(host)) {
    throw new Error('Only local connections are available in this test.');
  }
  return connect.apply(this, args);
};

const listen = net.Server.prototype.listen;
net.Server.prototype.listen = function (...args) {
  const host = typeof args[0] === 'object' ? args[0]?.host : args[1];
  if (!local.has(host)) throw new Error('The test server must listen on loopback.');
  return listen.apply(this, args);
};
