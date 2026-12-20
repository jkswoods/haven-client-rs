// Tests only. Exercise Chrome's own codecs against the native room over loopback.
// The temporary local page and its signalling relay need no Haven account.
const http = require("node:http");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const readline = require("node:readline");
const { spawn } = require("node:child_process");
const { randomUUID } = require("node:crypto");

async function call() {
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
  canvas.width = 320;
  canvas.height = 180;
  const brush = canvas.getContext("2d");
  let frame = 0;
  setInterval(() => {
    brush.fillStyle = ++frame % 2 ? "green" : "teal";
    brush.fillRect(0, 0, canvas.width, canvas.height);
  }, 100);
  const share = canvas.captureStream(10);
  peer.addTrack(share.getVideoTracks()[0], share);
  peer.ontrack = ({ track }) => {
    const player = document.createElement(track.kind);
    player.srcObject = new MediaStream([track]);
    player.autoplay = true;
    document.body.append(player);
  };
  peer.onicecandidate = ({ candidate }) => {
    if (candidate?.address === "127.0.0.1") send("voice-ice-candidate", { candidate });
  };
  await send("screen", { id: share.id });
  const offer = await peer.createOffer();
  await peer.setLocalDescription(offer);
  await send("voice-offer", { offer, offerId: "browser" });
  const early = [];
  for (let tick = 0; ; tick++) {
    for (const [event, body] of await fetch(location.pathname + "/events").then(r => r.json())) {
      if (event === "voice-ice-candidate") early.push(body.candidate);
      if (event === "voice-answer") await peer.setRemoteDescription(body.answer);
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
      let audible = false, frames = 0;
      (await peer.getStats()).forEach(s => {
        if (s.type !== "inbound-rtp") return;
        if (s.kind === "audio") audible ||= s.packetsReceived > 10 && s.totalAudioEnergy > 0;
        if (s.kind === "video") frames += s.framesDecoded || 0;
      });
      await send("stats", { audible, frames, state: peer.connectionState });
    }
    await new Promise(resolve => setTimeout(resolve, 35));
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
  if (req.url === route && req.method === "GET") {
    res.setHeader("Content-Type", "text/html");
    return res.end('<!doctype html><body><script>(' + call.toString() +
      ')().catch(e => fetch(location.pathname, { method: "POST", body: JSON.stringify(["error", {name: e.name, message: e.message}]) }));</script>');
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
  const browser = spawn("google-chrome", [
    "--headless", "--no-first-run", "--disable-background-networking",
    "--disable-component-update", "--disable-gpu", "--mute-audio",
    "--autoplay-policy=no-user-gesture-required", "--allow-loopback-in-peer-connection",
    "--user-data-dir=" + profile, "http://127.0.0.1:" + server.address().port + route,
  ], { stdio: "ignore" });
  const timer = setTimeout(() => browser.kill(), 40000);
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
