"""907 temporal stability metric for NR over a camera pan (numpy only).

python -I tools/ngx-nr/flicker.py <run>/nr/window [more windows...]

Input: off_NNNNN.rgb / on_NNNNN.rgb, 960x540 RGB8 centre crops of consecutive frames
(D2R_DLSS_NR_WINDOW). For each consecutive pair the global integer image shift is estimated
from the NR-off frames by phase correlation (the map camera pans by translation). With
d_t = on_t - off_t (the NR change):
  nr_flicker  = mean |d_t - shift(d_{t-1})|      (temporal instability NR adds; lower = stabler)
  on_residual = mean |on_t - shift(on_{t-1})|,  off_residual likewise (motion-compensated
                frame difference of the shown image; off is the native baseline)
"""
import json, sys
from pathlib import Path
import numpy as np

W, H = 960, 540


def load(p):
    return np.frombuffer(p.read_bytes(), np.uint8).reshape(H, W, 3).astype(np.float32)


def shift_of(a, b):
    ga, gb = a.mean(2), b.mean(2)
    fa, fb = np.fft.fft2(ga - ga.mean()), np.fft.fft2(gb - gb.mean())
    r = fa * np.conj(fb)
    c = np.fft.ifft2(r / (np.abs(r) + 1e-9)).real
    y, x = np.unravel_index(np.argmax(c), c.shape)
    if y > H // 2:
        y -= H
    if x > W // 2:
        x -= W
    return int(y), int(x)  # a(p) ~ b(p - (y, x))


def compare(cur, prev, dy, dx):
    m = max(abs(dy), abs(dx)) + 2
    c = cur[m:H - m, m:W - m]
    p = prev[m - dy:H - m - dy, m - dx:W - m - dx]
    return float(np.abs(c - p).mean())


def run(d):
    d = Path(d)
    frames = sorted(int(p.stem.split("_")[1]) for p in d.glob("off_*.rgb") if (d / f"on_{p.stem.split('_')[1]}.rgb").exists())
    rows = []
    prev = None
    for f in frames:
        off, on = load(d / f"off_{f:05d}.rgb"), load(d / f"on_{f:05d}.rgb")
        if prev is not None and prev[0] == f - 1:
            _, poff, pon = prev
            dy, dx = shift_of(off, poff)
            rows.append({"frame": f, "shift": [dy, dx], "nr_flicker": compare(on - off, pon - poff, dy, dx),
                         "on_residual": compare(on, pon, dy, dx), "off_residual": compare(off, poff, dy, dx)})
        prev = (f, off, on)
    mean = lambda k: float(np.mean([r[k] for r in rows])) if rows else None
    return {"window": str(d), "pairs": len(rows), "nr_flicker_mean": mean("nr_flicker"), "on_residual_mean": mean("on_residual"),
            "off_residual_mean": mean("off_residual"), "mean_abs_shift_px": float(np.mean([abs(r["shift"][0]) + abs(r["shift"][1]) for r in rows])) if rows else None}


if __name__ == "__main__":
    print(json.dumps([run(d) for d in sys.argv[1:]], indent=1))
