// Brotli sizes for a file of blobs, each written as a 4-byte little-endian length and then its bytes.
// Prints a JSON list of [compressed bytes, milliseconds]. Quality 11, window 22 bits (the defaults of the brotli tool).
import { readFileSync } from "node:fs";
import { brotliCompressSync, constants } from "node:zlib";

const data = readFileSync(process.argv[2]);
const out = [];
for (let at = 0; at < data.length;) {
  const length = data.readUInt32LE(at);
  const blob = data.subarray(at + 4, at + 4 + length);
  at += 4 + length;
  const start = performance.now();
  const packed = brotliCompressSync(blob, {
    params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22, [constants.BROTLI_PARAM_SIZE_HINT]: length },
  });
  out.push([packed.length, Math.round((performance.now() - start) * 1000) / 1000]);
}
console.log(JSON.stringify(out));
