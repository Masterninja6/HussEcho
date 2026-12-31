// The signature that HussEcho checks before it installs an update (minisign, the prehashed kind).
// node sign.js new <key file>            makes a key and prints the public half for src/hussupd.rs. Never over an old key: every copy
//                                        out there only takes updates signed with the key it was built with
// node sign.js <key file> <setup.exe>    prints the signature for update.json
const fs = require("fs"), c = require("crypto");
const b64 = (b) => Buffer.from(b).toString("base64");
const raw = (k) => k.export({ type: "spki", format: "der" }).subarray(-32);
const [a, f] = process.argv.slice(2);
if (a === "new") {
  const { privateKey, publicKey } = c.generateKeyPairSync("ed25519");
  const id = c.randomBytes(8);
  fs.writeFileSync(f, JSON.stringify({ id: id.toString("hex"), key: privateKey.export({ type: "pkcs8", format: "pem" }) }), { flag: "wx", mode: 0o600 });
  console.log(b64(`untrusted comment: minisign public key: HussEcho\n${b64(Buffer.concat([Buffer.from("Ed"), id, raw(publicKey)]))}\n`));
} else {
  const s = JSON.parse(fs.readFileSync(a, "utf8")), key = c.createPrivateKey(s.key);
  const sig = c.sign(null, c.createHash("blake2b512").update(fs.readFileSync(f)).digest(), key);
  const note = `timestamp:${Math.floor(Date.now() / 1000)}\tfile:HussEcho-Setup.exe`;
  const all = c.sign(null, Buffer.concat([sig, Buffer.from(note)]), key);
  console.log(b64(`untrusted comment: signature from HussEcho\n${b64(Buffer.concat([Buffer.from("ED"), Buffer.from(s.id, "hex"), sig]))}\ntrusted comment: ${note}\n${b64(all)}\n`));
}
