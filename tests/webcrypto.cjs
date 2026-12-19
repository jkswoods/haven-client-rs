// Opt-in test fixture. No network or real account is used.
const fs = require("node:fs");
const vm = require("node:vm");
const crypto = require("node:crypto").webcrypto;
const { wrapped, publicKey, password, group } = JSON.parse(fs.readFileSync(0, "utf8"));
const window = {};
vm.runInNewContext(fs.readFileSync(process.argv[1], "utf8"), {
  crypto, TextEncoder, TextDecoder, btoa, atob, window,
});
(async () => {
  const Haven = window.HavenE2E;
  const client = new Haven();
  const secret = await Haven.deriveWrappingKey(password);
  const own = await client._unwrap(secret, wrapped.encryptedKey, wrapped.salt);
  if (own.x !== publicKey.x || own.y !== publicKey.y) throw Error("Key mismatch");
  client._keyPair = await client._importPair(own);
  const gc = require(require("node:path").join(require("node:path").dirname(process.argv[1]), "e2e-group.js"));
  const pair = await client.pairKey(7, publicKey);
  const profile = JSON.parse(group.backup);
  const clear = await crypto.subtle.decrypt(
    {name: "AES-GCM", iv: gc._unb64(profile.iv)}, await client._signingWrapKey(), gc._unb64(profile.ct)
  );
  const signingPrivateKey = await crypto.subtle.importKey("jwk",
    JSON.parse(new TextDecoder().decode(clear)), {name:"ECDSA",namedCurve:"P-256"},false,["sign"]);
  const pub = group.publication;
  const epochKey = await gc.unwrapEpochKey(pub.keys[0].wrappedKey, pair);
  const signingPublicJwk = pub.roster[0].signJwk;
  const channelId=91, senderId=7, epoch=3;
  const fields = {channelId,epoch,publisherId:senderId,keyCommit:await gc.epochKeyCommit(epochKey),roster:await gc.rosterDigest(pub.roster)};
  if (!await gc.verifyEpoch(signingPublicJwk,pub.sig,fields)) throw Error("Bad membership statement");
  const opened = await gc.decryptGroupMessage(group.envelope, {epochKey,channelId,senderId,signingPublicJwk});
  if (!opened.ok || opened.plaintext !== "Signed in Rust 📦") throw Error("Could not verify Rust message");
  const prev=await gc.envelopeHash(group.envelope);
  const reply=await gc.encryptGroupMessage("Signed in Haven ✉️", {epochKey,epoch,channelId,senderId,prev,signingPrivateKey});
  const statement={
    epoch,wrappedBy:senderId,publishedBy:senderId,roster:pub.roster,
    wrappedKey: await gc.wrapEpochKey(epochKey,pair),sig: await gc.signEpoch(signingPrivateKey,fields),
  };
  client._sharedKeys = {};
  client._keyPair = await client._generate();
  client._ready = true;
  const other = await crypto.subtle.exportKey("jwk", client._keyPair.publicKey);
  const backup = await client._wrap(secret);
  const text = await client.encrypt("Haven ↔ Rust 🎯", 2, publicKey);
  const bytes = await client.encryptBytes(new TextEncoder().encode("image bytes"), 2, publicKey);
  const verification = await client.getVerificationCode(publicKey, other);
  process.stdout.write(JSON.stringify({ backup, text, statement, reply, bytes: Buffer.from(bytes).toString("base64"), verification }));
})().catch(() => { process.exitCode = 1; });
