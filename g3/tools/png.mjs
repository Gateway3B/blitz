// Minimal PNG reading and writing for the g3 tools (8-bit RGB/RGBA, no interlace).
import { deflateSync, inflateSync, crc32 } from "node:zlib";

/** Decodes a PNG buffer to `{ width, height, channels, rows }` (rows: tightly packed bytes). */
export function decodePng(file) {
  let header, data = [];
  for (let offset = 8; offset < file.length; ) {
    const length = file.readUInt32BE(offset);
    const type = file.toString("latin1", offset + 4, offset + 8);
    const body = file.subarray(offset + 8, offset + 8 + length);
    offset += 12 + length;
    if (type === "IHDR") header = { width: body.readUInt32BE(0), height: body.readUInt32BE(4), depth: body[8], colour: body[9] };
    else if (type === "IDAT") data.push(body);
  }
  const channels = { 2: 3, 6: 4 }[header.colour];
  if (!channels || header.depth !== 8) throw new Error(`Unsupported PNG (colour ${header.colour}, depth ${header.depth})`);
  const stride = header.width * channels;
  const raw = inflateSync(Buffer.concat(data));
  const rows = Buffer.alloc(stride * header.height);
  for (let y = 0; y < header.height; y++) {
    const filter = raw[y * (stride + 1)], source = y * (stride + 1) + 1, target = y * stride;
    for (let x = 0; x < stride; x++) {
      const left = x >= channels ? rows[target + x - channels] : 0;
      const up = y ? rows[target - stride + x] : 0;
      const upLeft = y && x >= channels ? rows[target - stride + x - channels] : 0;
      const p = left + up - upLeft, pa = Math.abs(p - left), pb = Math.abs(p - up), pc = Math.abs(p - upLeft);
      const paeth = pa <= pb && pa <= pc ? left : pb <= pc ? up : upLeft;
      rows[target + x] = (raw[source + x] + [0, left, up, (left + up) >> 1, paeth][filter]) & 0xff;
    }
  }
  return { ...header, channels, rows };
}

/** Encodes tightly packed RGB bytes as a PNG buffer. */
export function encodePngRgb(width, height, rgb) {
  const stride = width * 3;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) rgb.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
  const chunk = (type, body) => {
    const out = Buffer.alloc(12 + body.length);
    out.writeUInt32BE(body.length, 0);
    out.write(type, 4, "latin1");
    body.copy(out, 8);
    out.writeUInt32BE(crc32(out.subarray(4, 8 + body.length)), 8 + body.length);
    return out;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(raw, { level: 6 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
