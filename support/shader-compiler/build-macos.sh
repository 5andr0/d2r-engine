#!/bin/bash
# Compiler dependency only. Pinned source acquisition; no game input/GPU/audio.
set -euo pipefail
umask 077
die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }
build_dir= cmake_path= source_dir_arg= source_cache= offline=OFF
while [[ $# -gt 0 ]]; do
  case "$1" in
    --help|-h) printf 'Usage: bash support/shader-compiler/build-macos.sh --build-dir /absolute/NEW-build [--cmake /absolute/cmake] [--source-dir /absolute/verified-dependencies] [--source-cache /absolute/cache] [--offline]\n'; exit 0 ;;
    --offline) [[ "$offline" == OFF ]] || die 'Repeated --offline'; offline=ON; shift ;;
    --build-dir|--cmake|--source-dir|--source-cache)
      [[ $# -ge 2 && -n "$2" ]] || die "Missing value for $1"
      key="$1"; value="$2"; shift 2
      case "$key" in
        --build-dir) [[ -z "$build_dir" ]] || die 'Repeated --build-dir'; build_dir="$value" ;;
        --cmake) [[ -z "$cmake_path" ]] || die 'Repeated --cmake'; cmake_path="$value" ;;
        --source-dir) [[ -z "$source_dir_arg" ]] || die 'Repeated --source-dir'; source_dir_arg="$value" ;;
        --source-cache) [[ -z "$source_cache" ]] || die 'Repeated --source-cache'; source_cache="$value" ;;
      esac ;;
    *) die "Unknown option: $1" ;;
  esac
done
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || die 'Run natively on an Apple Silicon Mac'
source_dir="$(cd -P -- "$(dirname -- "$0")" && pwd)"
[[ "$build_dir" == /* && "$build_dir" != */ && "${build_dir##*/}" != . && "${build_dir##*/}" != .. ]] || die 'Use an absolute new build directory without a trailing slash'
parent="$(cd -P -- "$(dirname -- "$build_dir")" && pwd)" || die 'Build parent must exist'
build_dir="$parent/${build_dir##*/}"
[[ "$build_dir" != "$source_dir" && "$build_dir" != "$source_dir/"* ]] || die 'Build outside the compiler source directory'
[[ ! -e "$build_dir" && ! -L "$build_dir" ]] || die 'Build directory already exists; preserve it and choose a new name'
if [[ -z "$cmake_path" ]]; then cmake_path="$(command -v cmake || true)"; fi
[[ "$cmake_path" == /* && -x "$cmake_path" ]] || die 'Official CMake >=3.20 must be installed separately; supply --cmake if needed'
ctest_path="$(dirname -- "$cmake_path")/ctest"
[[ -x "$ctest_path" ]] || die 'The matching CTest executable is required'
clang_path="$(xcrun --find clang)"
sdk="$(xcrun --sdk macosx --show-sdk-path)"
mkdir "$build_dir"
current_step=source-acquisition
trap 'code=$?; printf "exit_code\t%s\nlast_step\t%s\n" "$code" "$current_step" >> "$build_dir/status.tsv"' EXIT
if [[ -z "$source_dir_arg" ]]; then source_dir_arg="$build_dir/_deps/shader-compiler-source"; fi
[[ "$source_dir_arg" == /* ]] || die '--source-dir must be absolute'
acquire_args=("-DD2R_COMPILER_SOURCE_ROOT=$source_dir_arg" "-DD2R_COMPILER_OFFLINE=$offline")
if [[ -n "$source_cache" ]]; then
  [[ "$source_cache" == /* ]] || die '--source-cache must be absolute'
  acquire_args+=("-DD2R_COMPILER_DOWNLOAD_DIR=$source_cache")
fi
"$cmake_path" "${acquire_args[@]}" -P "$source_dir/AcquireSources.cmake" > "$build_dir/source-integrity.log" 2>&1
{ sw_vers; "$cmake_path" --version; xcrun clang --version; printf 'sdk\t%s\narch\tarm64\n' "$sdk"; } > "$build_dir/environment.txt" 2>&1
current_step=configure
"$cmake_path" -S "$source_dir" -B "$build_dir" -G 'Unix Makefiles' \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_ARCHITECTURES=arm64 \
  "-DD2R_COMPILER_SOURCE_ROOT=$source_dir_arg" "-DD2R_COMPILER_OFFLINE=$offline" \
  -DCMAKE_C_COMPILER="$clang_path" -DCMAKE_OSX_SYSROOT="$sdk" > "$build_dir/configure.log" 2>&1
current_step=build
"$cmake_path" --build "$build_dir" --config Release --parallel 2 > "$build_dir/build.log" 2>&1
current_step=public-abi
"$ctest_path" --test-dir "$build_dir" --output-on-failure > "$build_dir/ctest.log" 2>&1
"$build_dir/shader_compiler_abi" "$build_dir/libvkd3d_shader10.dylib" > "$build_dir/abi.json" 2>&1
shasum -a 256 "$build_dir/libvkd3d_shader10.dylib" "$build_dir/shader_compiler_abi" > "$build_dir/binary-hashes.sha256"
current_step=complete
printf 'Compiler build and public ABI: PASS\nCompiler module: %s/libvkd3d_shader10.dylib\n' "$build_dir"
printf 'Original-shader output parity and Metal rendering remain separate checks.\n'
