// Tests only. Exercise Chrome's own codecs against the native room over loopback.
// The temporary local page and its signalling relay need no Haven account.
const http = require("node:http");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const readline = require("node:readline");
const { spawn } = require("node:child_process");
const { randomUUID } = require("node:crypto");

const mode = process.argv[2] || "simultaneous";
if (!["simultaneous", "added", "late", "delayed", "late-id", "retry", "camera", "haven"].includes(mode)) {
  throw new Error("Unknown browser sharing scenario");
}

async function call(mode) {
  const peer = new RTCPeerConnection({ iceServers: [] });
  const send = (event, body) => fetch(location.pathname, {
    method: "POST", body: JSON.stringify([event, body])
  });
  const audio = new AudioContext();
  await audio.resume();
  const oscillator = audio.createOscillator();
  oscillator.frequency.value = 740;
  const destination = audio.createMediaStreamDestination();
  oscillator.connect(destination);
  oscillator.start();
  const mic = destination.stream;
  peer.addTrack(mic.getAudioTracks()[0], mic);

  const canvas = document.createElement("canvas");
  canvas.width = mode === "simultaneous" ? 320 : 1280;
  canvas.height = mode === "simultaneous" ? 180 : 720;
  const brush = canvas.getContext("2d");
  let frame = 0;
  setInterval(() => {
    brush.fillStyle = ++frame % 2 ? "green" : "teal";
    brush.fillRect(0, 0, canvas.width, canvas.height);
    brush.fillStyle = "white";
    brush.fillRect(frame * 19 % canvas.width, 2, 30, canvas.height - 4);
  }, 50);
  let share, sequence = 0, stopping = false, gameTone;
  async function negotiate() {
    const offer = await peer.createOffer();
    await peer.setLocalDescription(offer);
    await send("voice-offer", { offer, offerId: "browser-" + ++sequence });
  }
  async function startShare() {
    share = canvas.captureStream(20);
    share.getVideoTracks()[0].contentHint = "motion";
    if (mode !== "simultaneous") {
      const game = audio.createMediaStreamDestination();
      gameTone = audio.createOscillator();
      gameTone.frequency.value = 330;
      gameTone.connect(game);
      gameTone.start();
      share.addTrack(game.stream.getAudioTracks()[0]);
    }
    const info = { username: "Test player", streamId: share.id,
                   hasAudio: !!share.getAudioTracks().length, transport: "browser" };
    if (mode === "late" && !sequence) {
      await send("active-screen-sharers", { sharers: [{ id: 2, ...info }] });
    } else {
      await send("screen-share-started", { userId: 2, ...info });
    }
    for (const track of share.getTracks()) peer.addTrack(track, share);
  }
  peer.ontrack = ({ track }) => {
    const player = document.createElement(track.kind);
    player.srcObject = new MediaStream([track]);
    player.autoplay = true;
    document.body.append(player);
  };
  peer.onicecandidate = ({ candidate }) => {
    if (candidate?.address === "127.0.0.1") send("voice-ice-candidate", { candidate });
  };
  if (mode === "camera") {
    const webcam = document.createElement("canvas");
    const red = webcam.getContext("2d");
    setInterval(() => { red.fillStyle = "red"; red.fillRect(0, 0, 300, 150); }, 80);
    const cam = webcam.captureStream(10);
    await send("webcam-started", { userId: 2, streamId: cam.id });
    peer.addTrack(cam.getVideoTracks()[0], cam);
  }
  if (mode === "simultaneous" || mode === "late") await startShare();
  if (mode === "simultaneous" || mode === "added") await negotiate();
  const early = [];
  for (let tick = 0; ; tick++) {
    for (const [event, body] of await fetch(location.pathname + "/events").then(r => r.json())) {
      if (event === "add-share") {
        if (!share) await startShare();
        // Simulate the browser skipping an offer while its peer is busy.
        if (mode === "retry" && !sequence) continue;
        await negotiate();
      }
      if (event === "stop-share") {
        await send("screen-share-stopped", {userId: 2});
        for (const sender of peer.getSenders()) {
          if (share.getTracks().includes(sender.track)) {
            sender.track.stop();
            peer.removeTrack(sender);
          }
        }
        gameTone?.stop();
        share = null;
        stopping = true;
        await negotiate();
      }
      if (event === "request-screen-renegotiate" && share && peer.signalingState === "stable") await negotiate();
      if (event === "voice-ice-candidate") early.push(body.candidate);
      if (event === "voice-answer") {
        await peer.setRemoteDescription(body.answer);
        if (stopping) {
          stopping = false;
          await send("stop-confirmed", {});
        }
      }
      if (event === "voice-offer") {
        await peer.setRemoteDescription(body.offer);
        const answer = await peer.createAnswer();
        await peer.setLocalDescription(answer);
        await send("voice-answer", { answer, offerId: body.offerId });
      }
      if (peer.remoteDescription) {
        while (early.length) await peer.addIceCandidate(early.shift());
      }
    }
    if (tick % 8 === 0) {
      let audible = false, frames = 0, sent = 0;
      (await peer.getStats()).forEach(s => {
        if (s.type === "outbound-rtp" && s.kind === "video") sent += s.framesSent || 0;
        if (s.type !== "inbound-rtp") return;
        if (s.kind === "audio") audible ||= s.packetsReceived > 10 && s.totalAudioEnergy > 0;
        if (s.kind === "video") frames += s.framesDecoded || 0;
      });
      await send("stats", { audible, frames, sent, state: peer.connectionState });
    }
    await new Promise(resolve => setTimeout(resolve, 35));
  }
}

// Additional loopback test with a disposable, stock Haven server. Use
// its actual VoiceManager, Socket.IO and ICE config. Only replace physical
// devices with predictable tracks. No code from Haven is bundled here.
async function haven() {
  // VoiceManager mounts one audio element per speaker here. Without it
  // Chrome can receive RTP packets without ever decoding them for playout.
  document.body.appendChild(document.createElement("div")).id = "audio-container";
  const next = async () => {
    for (;;) {
      const events = await fetch(location.pathname + "/events").then(r => r.json());
      if (events.length) return events[0];
      await new Promise(resolve => setTimeout(resolve, 35));
    }
  };
  const [event, auth] = await next();
  if (event !== "login") throw new Error("Expected fixture session");
  localStorage.setItem("haven_token", auth.token);
  localStorage.setItem("haven_noise_mode", "off");
  const ctx = new AudioContext();
  await ctx.resume();
  function sound(hz) {
    const tone = ctx.createOscillator();
    const dest = ctx.createMediaStreamDestination();
    tone.frequency.value = hz;
    tone.connect(dest);
    tone.start();
    return dest.stream;
  }
  navigator.mediaDevices.getUserMedia = async () => sound(740);
  navigator.mediaDevices.getDisplayMedia = async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 1280;
    canvas.height = 720;
    const brush = canvas.getContext("2d");
    let n = 0;
    const timer = setInterval(() => {
      brush.fillStyle = ++n % 2 ? "green" : "teal";
      brush.fillRect(0, 0, canvas.width, canvas.height);
      brush.fillStyle = "white";
      brush.fillRect((n * 13) % canvas.width, 0, 22, canvas.height);
    }, 50);
    const share = canvas.captureStream(20);
    share.addTrack(sound(330).getAudioTracks()[0]);
    share.getVideoTracks()[0].onmute = () => clearInterval(timer);
    return share;
  };
  const socket = io({ auth: { token: auth.token }, transports: ["polling"], reconnection: false });
  let watched = false, unwatched = false;
  socket.on("stream-viewers-update", ({ streams }) => {
    const mine = streams.find(s => s.sharerId === auth.id);
    if (!mine) return;
    if (mine.viewers.length === 1) watched = true;
    if (watched && !mine.viewers.length) unwatched = true;
  });
  const channels = new Promise((resolve, reject) => {
    socket.once("channels-list", resolve);
    socket.once("connect_error", () => reject(new Error("Fixture connection failed")));
  });
  const voice = new VoiceManager(socket);
  voice.localUserId = auth.id;
  // These are the streams routed by stock VoiceManager. Let Chrome actually
  // play the pictures so that an ontrack event with a blank video fails.
  const displays = new Map();
  function attach(kind, stream) {
    const last = displays.get(kind);
    const track = stream?.getVideoTracks()[0];
    if (last?.srcObject?.getVideoTracks()[0] === track && track) return;
    if (last) {
      last.srcObject = null;
      last.remove();
      displays.delete(kind);
    }
    if (!track) return;
    const view = document.body.appendChild(document.createElement("video"));
    view.muted = true;
    view.autoplay = true;
    view.srcObject = new MediaStream([track]);
    displays.set(kind, view);
  }
  voice.onScreenStream = (id, stream) => attach("game", stream);
  voice.onWebcamStream = (id, stream) => attach("camera", stream);
  function audible(id) {
    const analyser = voice.analysers.get(id)?.analyser;
    if (!analyser) return false;
    const pcm = new Float32Array(analyser.fftSize);
    analyser.getFloatTimeDomainData(pcm);
    return pcm.some(x => Math.abs(x) > 0.005);
  }
  let watching, beforeSwitch;
  // Probe the *screen element's* audio after Haven routes it. Packet counts
  // alone also pass for silence or a misrouted microphone. Leave playout on
  // the original element and never send the analyser to a speaker.
  let probe;
  function gameSignal(element) {
    const stream = element?.srcObject;
    const track = stream?.getAudioTracks()[0];
    if (probe?.track !== track) {
      probe?.source.disconnect();
      probe = undefined;
      if (track) {
        const source = ctx.createMediaStreamSource(new MediaStream([track]));
        const analyser = ctx.createAnalyser();
        analyser.fftSize = 2048;
        analyser.smoothingTimeConstant = 0;
        source.connect(analyser);
        probe = { source, track, analyser, bins: new Float32Array(analyser.frequencyBinCount) };
      }
    }
    if (!probe || track.readyState !== "live" || track.muted || !track.enabled ||
        element.paused || element.muted || !element.volume || element.readyState < 2) return "unavailable";
    const { analyser, bins } = probe;
    analyser.getFloatFrequencyData(bins);
    const peak = hz => {
      const bin = Math.round(hz * analyser.fftSize / ctx.sampleRate);
      return Math.max(bins[bin - 1], bins[bin], bins[bin + 1]);
    };
    if (peak(1000) > -40 && peak(1000) > peak(500) + 12) return "game";
    return bins.every(value => value < -60) ? "silent" : "other";
  }
  async function checkNative(phase) {
    const game = ["check-both", "check-game", "check-muted-game", "check-muted-mic", "check-paused", "check-switched"].includes(phase);
    const camera = phase === "check-both" || phase === "check-camera";
    const paused = phase === "check-paused";
    const switched = phase === "check-switched";
    if (paused) beforeSwitch = { player: displays.get("game"), id: watching };
    // Chrome may reuse a receiver (including its immutable track ID) for a
    // later share on the same connection. Match that receiver's media section
    // to the *current* advertised stream and sender track on the wire.
    let connection;
    function routed(track, source, streamId) {
      if (!track || !streamId || !track.enabled || track.muted || track.readyState !== "live") return false;
      if (auth.relay) return consumer(source)?.track.id === track.id;
      const mid = connection?.getTransceivers().find(t => t.receiver.track === track)?.mid;
      if (mid == null) return false;
      const lines = connection.remoteDescription?.sdp.split(/(?=^m=)/m)
        .map(section => section.trim().split(/\r?\n/)).find(lines => lines.includes("a=mid:" + mid));
      return lines?.includes("a=msid:" + streamId + " " + track.kind + "-" + streamId) === true;
    }
    // mediasoup assigns new track IDs at the relay. Use the source
    // attached by Haven's relay session to check what Chrome played.
    const consumers = () => Array.from(voice._relay?.consumers.values() ?? []);
    const consumer = source => consumers().find(c => c.source === source)?.consumer;
    const frames = view => view.getVideoPlaybackQuality().totalVideoFrames;
    const initial = new Map(Array.from(displays, ([key, view]) => [key, [view, frames(view)]]));
    function playing(kind, streamId, want) {
      const view = displays.get(kind);
      if (!want) return !view && !streamId;
      if (!view || !routed(view.srcObject.getVideoTracks()[0],
          kind === "game" ? "screen" : "webcam", streamId)) return false;
      if (kind === "game" && (paused || switched)) {
        if (streamId !== beforeSwitch.id || view !== beforeSwitch.player) return false;
        if (view.videoWidth !== (paused ? 640 : 480)) return false;
      }
      const [previous, count] = initial.get(kind) ?? [null, 0];
      return view.videoWidth > 0 && frames(view) > (view === previous ? count : 0) + (paused ? 0 : 2);
    }
    let progress = {}, detail = {}, consecutive = 0;
    const initialPackets = new Map();
    for (let i = 0; i < 110; ++i) {
      await new Promise(resolve => setTimeout(resolve, 80));
      const id = auth.relay ? consumers().find(c => c.source === "mic")?.userId : voice.peers.keys().next().value;
      if (!id) continue;
      const gameId = voice.screenStreamIds.get(id);
      const cameraId = voice.webcamStreamIds.get(id);
      if (game && gameId && watching !== gameId) {
        // Haven's app sends this on opening a tile. VoiceManager alone
        // cannot start the server's paused screen consumer.
        socket.emit("stream-watch", { code: voice.currentChannel, sharerId: id });
        watching = gameId;
      }
      const element = document.getElementById("voice-audio-screen-" + id);
      const screen = element?.srcObject;
      const incoming = document.getElementById("voice-audio-" + id)?.srcObject;
      const packets = new Map();
      connection = voice.peers.get(id)?.connection;
      const audioSource = auth.relay ? consumer("screen-audio") : connection;
      if (audioSource && game) {
        (await audioSource.getStats()).forEach(s => {
          if (s.type === "inbound-rtp") packets.set(s.trackIdentifier, s);
        });
      }
      const gameAudio = screen?.getAudioTracks()[0]?.id;
      const mic = incoming?.getAudioTracks();
      const received = packets.get(gameAudio)?.packetsReceived;
      if (received !== undefined && !initialPackets.has(gameAudio)) initialPackets.set(gameAudio, received);
      const signal = gameSignal(element);
      progress = {
        // Chrome may choose a different track ID for an existing transceiver.
        // Check what actually made it to Haven's voice mixer.
        microphone: mic?.length === 1 && mic[0].id !== gameAudio && audible(id) === (phase !== "check-muted-mic"),
        soundtrack: game ? routed(screen?.getAudioTracks()[0], "screen-audio", gameId)
          && received - initialPackets.get(gameAudio) >= 5 : !screen,
        playout: signal === (game ? (phase === "check-muted-game" || paused ? "silent" : "game") : "unavailable"),
        game: playing("game", gameId, game),
        camera: playing("camera", cameraId, camera),
      };
      // Restrict failures to routing state. Avoid logging account, SDP or stream identifiers.
      detail = {
        announced: [!!gameId, !!cameraId], video: [...displays.keys()],
        audio: signal, received, state: connection?.signalingState,
        receivers: connection?.getTransceivers().map(t =>
          [t.receiver.track.kind, t.currentDirection, t.receiver.track.muted]),
      };
      consecutive = Object.values(progress).every(Boolean) ? consecutive + 1 : 0;
      if (consecutive >= 3) return;
    }
    throw new Error("Native track check " + phase + " " + JSON.stringify({ ...progress, ...detail }));
  }

  socket.emit("get-channels");
  const room = (await channels).find(c => !c.is_dm && c.voice_enabled !== 0);
  socket.emit("enter-channel", { code: room.code });
  const joined = new Promise(resolve => socket.once("voice-existing-users", resolve));
  await voice._fetchIceServers();
  if (voice.rtcConfig.iceServers.length) throw new Error("External ICE enabled");
  if (!(await voice.join(room.code))) throw new Error("Browser join rejected");
  if (voice.isMuted) throw new Error("Synthetic microphone started muted");
  const handshake = await joined;
  if (auth.relay && handshake.transport !== "relay") throw new Error("Expected the server relay");
  const report = name => fetch(location.pathname, {
    method: "POST", body: JSON.stringify([name, {}])
  });
  await report("joined");
  for (;;) {
    const [action] = await next();
    if (auth.relay && voice.peers.size !== 0) throw new Error("Unexpected direct peer");
    if (action === "check-two-mics") {
      // Verify incoming audio from both native callers, including the late
      // joiner whose first answer was dropped by the test harness.
      const ids = Array.from(voice.peers.keys());
      if (ids.length !== 2) throw new Error("Expected two native participants");
      let heard = 0;
      for (let i = 0; i < 50 && heard < 3; i++) {
        await new Promise(resolve => setTimeout(resolve, 50));
        if (ids.every(audible)) heard++;
      }
      if (heard < 3) throw new Error("Missing native microphone audio");
      await report("two-mics");
    } else if (["check-game", "check-muted-game", "check-muted-mic", "check-paused", "check-switched", "check-both", "check-camera", "check-voice"].includes(action)) {
      await checkNative(action);
      await report(action);
    } else if (action === "share") {
      if (!(await voice.shareScreen())) throw new Error("Browser share rejected");
    } else if (action === "stop") {
      for (let i = 0; !unwatched && i < 80; i++) {
        await new Promise(resolve => setTimeout(resolve, 50));
      }
      if (!unwatched) throw new Error("Missing viewer list update");
      await voice.stopScreenShare();
    }
  }
}

const route = "/" + randomUUID();
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "haven-webrtc-"));
const pending = [];
const input = readline.createInterface({ input: process.stdin });
input.on("line", line => pending.push(JSON.parse(line)));
const server = http.createServer(async (req, res) => {
  if (req.headers.host !== "127.0.0.1:" + server.address().port) return res.writeHead(403).end();
  res.setHeader("Cache-Control", "no-store");
  if (mode === "haven" && (req.url === "/js/voice.js" || req.url === "/api/ice-servers" ||
      req.url === "/js/voice-relay.js" || /^\/js\/vendor\/mediasoup-client\.js(?:\?v=[0-9.]+)?$/.test(req.url) ||
      req.url.startsWith("/socket.io/"))) {
    // Keep the fixture same-origin without writing a file into Haven's web root.
    const port = Number(process.env.HAVEN_TEST_PORT);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return res.writeHead(400).end();
    const headers = { host: "127.0.0.1:" + port };
    for (const name of ["authorization", "content-type", "content-length"]) {
      if (req.headers[name]) headers[name] = req.headers[name];
    }
    const upstream = http.request({ hostname: "127.0.0.1", port, path: req.url, method: req.method, headers },
      reply => { res.writeHead(reply.statusCode, reply.headers); reply.pipe(res); });
    upstream.on("error", () => res.writeHead(502).end());
    res.on("close", () => upstream.destroy());
    req.pipe(upstream);
    return;
  }
  if (req.url === route && req.method === "GET") {
    res.setHeader("Content-Type", "text/html");
    const scripts = mode === "haven" ? '<script src="/socket.io/socket.io.js"></script><script src="/js/voice-relay.js"></script><script src="/js/voice.js"></script>' : '';
    const test = mode === "haven" ? haven : call;
    return res.end('<!doctype html><body>' + scripts + '<script>(' + test.toString() +
      ')(' + JSON.stringify(mode) + ').catch(e => fetch(location.pathname, { method: "POST", body: JSON.stringify(["error", {name: e.name, message: e.message}]) }));</script>');
  }
  if (req.url === route && req.method === "POST") {
    let body = "";
    for await (const chunk of req) {
      body += chunk;
      if (body.length > 65536) return res.writeHead(413).end();
    }
    process.stdout.write(JSON.stringify(JSON.parse(body)) + "\n");
    return res.end();
  }
  if (req.url === route + "/events") return res.end(JSON.stringify(pending.splice(0)));
  res.writeHead(404).end();
});

server.listen(0, "127.0.0.1", () => {
  const chrome = process.platform === "darwin"
    ? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    : "google-chrome";
  const browser = spawn(chrome, [
    "--headless", "--no-first-run", "--disable-background-networking",
    "--no-default-browser-check", "--use-mock-keychain", "--disable-sync",
    "--disable-component-update", "--disable-gpu", "--mute-audio",
    "--use-fake-device-for-media-stream", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
    "--autoplay-policy=no-user-gesture-required", "--allow-loopback-in-peer-connection",
    "--user-data-dir=" + profile, "http://127.0.0.1:" + server.address().port + route,
  ], { stdio: "ignore" });
  const timer = setTimeout(() => browser.kill(), mode === "haven" ? 80000 : 40000);
  let finished = false;
  input.once("close", () => { finished = true; browser.kill(); });
  browser.once("close", async () => {
    clearTimeout(timer);
    server.close();
    server.closeAllConnections();
    // Chrome helpers can finish writing after the main process has exited.
    // Retry the whole profile if a helper recreates a directory during removal.
    for (let attempt = 1; ; attempt++) {
      await new Promise(resolve => setTimeout(resolve, attempt * 150));
      try {
        await fs.promises.rm(profile, { recursive: true, force: true });
        break;
      } catch (error) {
        if (attempt === 8 || !["ENOTEMPTY", "EBUSY"].includes(error.code)) throw error;
      }
    }
    process.exit(finished ? 0 : 1);
  });
});
