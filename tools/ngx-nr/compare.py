"""907 A/B helper (numpy + zlib only): PNG off/on -> side-by-side full view, 2x crop, stats.

python -I tools/ngx-nr/compare.py OFF.png ON.png OUT_PREFIX [x y w h]
Writes OUT_PREFIX-full.png (both halves at 50%), OUT_PREFIX-crop.png (crop, 2x nearest) and
prints JSON stats (changed pixel %, mean/max abs RGB delta, PSNR).
"""
import json, struct, sys, zlib
import numpy as np


def read_png(path):
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", path
    pos, idat, w = 8, b"", 0
    while pos < len(data):
        n, t = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        if t == b"IHDR":
            w, h, depth, ctype = struct.unpack(">IIBB", body[:10])
            assert depth == 8 and ctype in (2, 6), (depth, ctype)
            ch = 3 if ctype == 2 else 4
        elif t == b"IDAT":
            idat += body
        pos += 12 + n
    raw = np.frombuffer(zlib.decompress(idat), np.uint8).reshape(h, 1 + w * ch)
    out = np.zeros((h, w * ch), np.int32)
    prev = np.zeros(w * ch, np.int32)
    for y in range(h):
        f, line = raw[y, 0], raw[y, 1:].astype(np.int32)
        if f == 0:
            cur = line
        elif f == 2:
            cur = (line + prev) & 255
        else:
            cur = np.zeros_like(line)
            for x in range(w * ch):
                a = cur[x - ch] if x >= ch else 0
                b = prev[x]
                c = prev[x - ch] if x >= ch else 0
                if f == 1:
                    p = a
                elif f == 3:
                    p = (a + b) >> 1
                else:
                    pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                    p = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                cur[x] = (line[x] + p) & 255
        out[y] = cur
        prev = cur
    return out.reshape(h, w, ch)[:, :, :3].astype(np.uint8)


def write_png(path, img):
    h, w, _ = img.shape
    raw = b"".join(b"\x00" + img[y].tobytes() for y in range(h))
    def chunk(t, b):
        return struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b) & 0xFFFFFFFF)
    open(path, "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b""))


def main():
    off, on, prefix = read_png(sys.argv[1]), read_png(sys.argv[2]), sys.argv[3]
    x, y, w, h = (int(v) for v in sys.argv[4:8]) if len(sys.argv) >= 8 else (760, 340, 480, 360)
    d = np.abs(off.astype(np.int32) - on.astype(np.int32))
    mse = float((d.astype(np.float64) ** 2).mean())
    stats = {"changedPixelPercent": float((d.sum(2) > 0).mean() * 100), "meanAbsRgbDelta": float(d.mean()), "maxAbsDelta": int(d.max()),
             "psnrDb": (10 * np.log10(255 ** 2 / mse)) if mse > 0 else None, "crop": [x, y, w, h]}
    half = lambda im: im[::2, ::2]
    gap = np.full((off.shape[0] // 2, 8, 3), 255, np.uint8)
    write_png(prefix + "-full.png", np.concatenate([half(off), gap, half(on)], 1))
    c = lambda im: im[y:y + h, x:x + w].repeat(2, 0).repeat(2, 1)
    write_png(prefix + "-crop.png", np.concatenate([c(off), np.full((h * 2, 8, 3), 255, np.uint8), c(on)], 1))
    print(json.dumps(stats))


if __name__ == "__main__":
    main()
