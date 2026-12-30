// node nameless.js <in.exe> <out.exe>: C:\Users\<me>\ in the exe becomes C:\Users\xxxxx\ (same length, so nothing moves)
const fs = require("fs"), me = require("os").homedir().split(/[\\/]/).pop();
const b = fs.readFileSync(process.argv[2]);
let n = 0;
for (const enc of ["latin1", "utf16le"])
  for (const sep of ["\\", "/"]) {
    const find = Buffer.from("Users" + sep + me, enc), put = Buffer.from("Users" + sep + "x".repeat(me.length), enc);
    for (let i = 0; (i = b.indexOf(find, i)) >= 0; i += find.length) { put.copy(b, i); n++; }
  }
// the name at the bottom left (community_me.slint) is Huss's own; a copy for others says "Me" (with a hard space: same length)
const own = Buffer.from("Echo ProfileHuss"), at = b.indexOf(own);
if (at < 0 || b.indexOf(own, at + 1) >= 0) throw new Error("the name in the corner wasn't found exactly once");
Buffer.from("Me\u00a0").copy(b, at + own.length - 4);
fs.writeFileSync(process.argv[3], b);
console.log(n + " paths, left: " + (b.indexOf(me) + 1 || b.indexOf(Buffer.from(me, "utf16le")) + 1));
