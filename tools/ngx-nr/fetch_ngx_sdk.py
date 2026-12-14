"""Fetch and verify the official NVIDIA NGX pieces used by crates/d2r-ngx-nr (907).

Nothing produced here is committed. The output directory is passed to the build as
D2R_NGX_SDK (see crates/d2r-ngx-nr/build.rs).

Sources (all official NVIDIA publications, pinned):
  1. github.com/NVIDIA/DLSS @ 9981c6350dc58c0ce21f024fd65e31e851c31689 (DLSS 310.9.16 SDK):
     include/nvsdk_ngx.h, nvsdk_ngx_defs.h, nvsdk_ngx_params.h, the Vulkan headers
     nvsdk_ngx_vk.h, nvsdk_ngx_defs_vk.h, nvsdk_ngx_helpers_vk.h (911), LICENSE.txt and the
     static-CRT NGX loader lib/Windows_x86_64/x64/nvsdk_ngx_s.lib. Verified by git blob SHA-1.
  2. The NVIDIA RTX Remix NGX DLSS Neural Rendering package rtx-remix-ngx_sdk_dlnr@2.7z,
     referenced by github.com/NVIDIAGameWorks/dxvk-remix @ 768e682 (packman-external.xml).
     Provides include/nvsdk_ngx_defs_dlssnr.h, include/nvsdk_ngx_helpers_dlssnr_vk.h (911),
     LICENSE.txt and the signed runtime
     lib/Windows_x86_64/rel/nvngx_dlssnr.dll 310.9.16. Verified by SHA-256.

Usage:
  python -I tools/ngx-nr/fetch_ngx_sdk.py --out %USERPROFILE%/.cache/d2r-ngx-sdk/907
         [--remix-archive <existing verified rtx-remix-ngx_sdk_dlnr@2.7z>] [--seven-zip <7z.exe>]
"""
import argparse, hashlib, json, shutil, subprocess, sys, tempfile, urllib.request
from pathlib import Path

DLSS_COMMIT = "9981c6350dc58c0ce21f024fd65e31e851c31689"
DLSS_RAW = f"https://raw.githubusercontent.com/NVIDIA/DLSS/{DLSS_COMMIT}/"
# path in NVIDIA/DLSS -> (output path, git blob sha1)
DLSS_FILES = {
    "include/nvsdk_ngx.h": ("include/nvsdk_ngx.h", "ae6b49174049eed69cc377b2fffd3c901651f764"),
    "include/nvsdk_ngx_defs.h": ("include/nvsdk_ngx_defs.h", "807fa2475e90214f6846b9b4840be92e7bd66b5b"),
    "include/nvsdk_ngx_params.h": ("include/nvsdk_ngx_params.h", "014d9f4adec600ea3677947b7f98258da9f9c7fc"),
    # 911 Vulkan route: NVSDK_NGX_VULKAN_* entry points and NVSDK_NGX_Resource_VK.
    "include/nvsdk_ngx_vk.h": ("include/nvsdk_ngx_vk.h", "70d895409132b68eff0d6027fb1ea2552d8c749b"),
    "include/nvsdk_ngx_defs_vk.h": ("include/nvsdk_ngx_defs_vk.h", "f02503e1ce90e5320053ca10883883ae71100136"),
    "include/nvsdk_ngx_helpers_vk.h": ("include/nvsdk_ngx_helpers_vk.h", "664ac5302ea62cb57cd03a3779cbe2fc0a418397"),
    "LICENSE.txt": ("licenses/NVIDIA-DLSS-SDK-LICENSE.txt", "80756566d773cdac55179c5ae16c4495df7f73b5"),
    "lib/Windows_x86_64/x64/nvsdk_ngx_s.lib": ("lib/nvsdk_ngx_s.lib", "dc416cf7c8c863dd2b3f0edc5f701fcd85c3f4f9"),
}
REMIX_URL = "https://d1oqksizpb0e3d.cloudfront.net/rtx-remix-ngx_sdk_dlnr@2.7z"
REMIX_MANIFEST = "https://github.com/NVIDIAGameWorks/dxvk-remix/blob/768e682de6449ae082d049547d6cfb28a7419d67/packman-external.xml"
REMIX_SHA256 = "4bb8651b3ac2180f23df1f39422c489810a13d445a94dc836c876c18c93ecefe"
# archive member -> (output path, sha256)
REMIX_FILES = {
    "include/nvsdk_ngx_defs_dlssnr.h": ("include/nvsdk_ngx_defs_dlssnr.h", "16b0ff55b136e6dd65ab8ef23b530e91f2f4fcd11f36d75e1175b9d99d7e0c5c"),
    # 911: the official NR Vulkan evaluation helper (parameter sequence reference for src/vk.rs).
    "include/nvsdk_ngx_helpers_dlssnr_vk.h": ("include/nvsdk_ngx_helpers_dlssnr_vk.h", "821f1434c8888db742310f09ce22571f3da4195afdf338c8d1c07f0296d8dce0"),
    "LICENSE.txt": ("licenses/NVIDIA-RTX-SDK-LICENSE.txt", "3027f23ca5a46dd9cb8183fbd522983a86f64d7daac5982912bf9f214671f294"),
    "lib/Windows_x86_64/rel/nvngx_dlssnr.dll": ("runtime/nvngx_dlssnr.dll", "2bc19bc09a7b89dd44f73e2ac0108fcc586e2154bdd0830f242f4f040e28789f"),
}


def blob_sha1(data: bytes) -> str:
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def sha256_file(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def get(url: str) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": "generic-client"})
    with urllib.request.urlopen(req, timeout=120) as r:
        return r.read()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--remix-archive", type=Path)
    ap.add_argument("--seven-zip", default=r"C:/Program Files/7-Zip/7z.exe")
    a = ap.parse_args()
    out: Path = a.out
    out.mkdir(parents=True, exist_ok=True)
    manifest = {"dlssCommit": DLSS_COMMIT, "remixPackage": REMIX_URL, "remixManifest": REMIX_MANIFEST, "files": {}}

    for src, (dst, want) in DLSS_FILES.items():
        target = out / dst
        data = target.read_bytes() if target.exists() else get(DLSS_RAW + src)
        got = blob_sha1(data)
        if got != want:
            raise SystemExit(f"{src}: git blob sha1 {got} != pinned {want}")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        manifest["files"][dst] = {"source": DLSS_RAW + src, "gitBlobSha1": got, "sha256": hashlib.sha256(data).hexdigest()}

    need = [d for d, (o, _) in REMIX_FILES.items() if not (out / o).exists()]
    tmp = None
    if need:
        archive = a.remix_archive
        if archive is None:
            tmp = Path(tempfile.mkdtemp(prefix="ngx-download-"))
            archive = tmp / "rtx-remix-ngx_sdk_dlnr@2.7z"
            req = urllib.request.Request(REMIX_URL, headers={"User-Agent": "generic-client"})
            with urllib.request.urlopen(req, timeout=600) as r, open(archive, "wb") as f:
                shutil.copyfileobj(r, f, 1 << 20)
        got = sha256_file(archive)
        if got != REMIX_SHA256:
            raise SystemExit(f"{archive}: sha256 {got} != pinned {REMIX_SHA256}")
        ex = Path(tempfile.mkdtemp(prefix="ngx-extract-"))
        members = [m.replace("/", "\\") for m in need]
        subprocess.run([a.seven_zip, "x", "-y", f"-o{ex}", str(archive), *members], check=True, stdout=subprocess.DEVNULL)
        for m in need:
            o, _ = REMIX_FILES[m]
            (out / o).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ex / m, out / o)
        shutil.rmtree(ex, ignore_errors=True)
    for m, (o, want) in REMIX_FILES.items():
        got = sha256_file(out / o)
        if got != want:
            raise SystemExit(f"{o}: sha256 {got} != pinned {want}")
        manifest["files"][o] = {"source": f"{REMIX_URL}!{m}", "sha256": got}
    if tmp:
        shutil.rmtree(tmp, ignore_errors=True)
    (out / "manifest.json").write_text(json.dumps(manifest, indent=1))
    print(f"NGX SDK pieces verified in {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
