#!/usr/bin/env bash
# Cross-compiles slim Windows x64 runtime dependencies for Konus on Linux (mingw-w64):
#   - Shared FFmpeg DLLs (avutil, avcodec, avformat, avfilter, swresample, swscale)
#   - Tiny dynamically-linked ffmpeg.exe (reuses the same shared FFmpeg DLLs)
#   - Slim libmpv-2.dll (OpenGL + WASAPI + D3D11VA/DXVA2/NVDEC, no Vulkan/shaderc/Lua/DVD/Blu-ray)
#
# Output:
#   $OUT_DIR/bundle/               (all runtime .dll/.exe + DEPS_VERSIONS.txt)
#   $OUT_DIR/konus-deps-win64.zip  (ready for GitHub Release / release.yml)
#   $OUT_DIR/SHA256SUMS.txt
#   $OUT_DIR/DEPS_VERSIONS.txt

set -euo pipefail

# Pinned upstream versions (overridable via environment variables).
ZLIB_TAG="${ZLIB_TAG:-v1.3.2}"
NV_CODEC_HEADERS_TAG="${NV_CODEC_HEADERS_TAG:-n12.1.14.1}"
DAV1D_TAG="${DAV1D_TAG:-1.6.0}"
FFMPEG_TAG="${FFMPEG_TAG:-n8.1.4}"
FREETYPE_TAG="${FREETYPE_TAG:-VER-2-14-3}"
FRIBIDI_TAG="${FRIBIDI_TAG:-v1.0.18}"
HARFBUZZ_TAG="${HARFBUZZ_TAG:-15.2.0}"
LIBASS_TAG="${LIBASS_TAG:-0.17.5}"
LIBPLACEBO_TAG="${LIBPLACEBO_TAG:-v7.387.0}"
MPV_TAG="${MPV_TAG:-v0.42.0}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT_DIR="$(mkdir -p "${OUT_DIR:-$PWD/deps-out}" && cd "${OUT_DIR:-$PWD/deps-out}" && pwd)"
WORK_DIR="${WORK_DIR:-/tmp/konus-deps-build}"
SRC_DIR="$WORK_DIR/src"
PREFIX="$WORK_DIR/prefix"
BUNDLE_DIR="$OUT_DIR/bundle"
JOBS="${JOBS:-$(nproc)}"

TARGET="x86_64-w64-mingw32"

# Prefer the win32 threading variant of mingw-w64 so no libwinpthread-1.dll is needed.
if command -v "${TARGET}-gcc-win32" >/dev/null 2>&1; then
    CC="${TARGET}-gcc-win32"
    CXX="${TARGET}-g++-win32"
else
    CC="${TARGET}-gcc"
    CXX="${TARGET}-g++"
fi
AR="${TARGET}-ar"
RANLIB="${TARGET}-ranlib"
STRIP="${TARGET}-strip"
WINDRES="${TARGET}-windres"
OBJDUMP="${TARGET}-objdump"
DLLTOOL="${TARGET}-dlltool"
PKG_CONFIG="pkg-config"

for tool in "$CC" "$CXX" "$AR" "$RANLIB" "$STRIP" "$WINDRES" "$OBJDUMP" meson ninja nasm git zip "$PKG_CONFIG"; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "ERROR: Required build tool not found: $tool" >&2
        exit 1
    fi
done

echo "==> Konus Windows x64 slim deps builder"
echo "    Compiler : $CC ($($CC -dumpversion))"
echo "    Work dir : $WORK_DIR"
echo "    Out dir  : $OUT_DIR"
echo "    Jobs     : $JOBS"

rm -rf "$WORK_DIR" "$BUNDLE_DIR"
mkdir -p "$SRC_DIR" "$PREFIX/include" "$PREFIX/lib/pkgconfig" "$PREFIX/bin" "$BUNDLE_DIR"

export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig"
export PKG_CONFIG_LIBDIR="$PREFIX/lib/pkgconfig"
export PATH="$PREFIX/bin:$PATH"

CROSS_FILE="$WORK_DIR/mingw64-cross.txt"
cat > "$CROSS_FILE" <<EOF
[binaries]
c = '$CC'
cpp = '$CXX'
ar = '$AR'
strip = '$STRIP'
windres = '$WINDRES'
dlltool = '$DLLTOOL'
nasm = 'nasm'
pkg-config = '$PKG_CONFIG'

[built-in options]
c_args = ['-I$PREFIX/include', '-D_WIN32_WINNT=0x0A00', '-DWINVER=0x0A00', '-ffunction-sections', '-fdata-sections']
cpp_args = ['-I$PREFIX/include', '-D_WIN32_WINNT=0x0A00', '-DWINVER=0x0A00', '-ffunction-sections', '-fdata-sections']
c_link_args = ['-L$PREFIX/lib', '-static-libgcc', '-Wl,--gc-sections']
cpp_link_args = ['-L$PREFIX/lib', '-static-libgcc', '-static-libstdc++', '-Wl,--gc-sections']

[properties]
sys_root = '$PREFIX'
pkg_config_libdir = '$PREFIX/lib/pkgconfig'
needs_exe_wrapper = true

[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
EOF

clone_tag() {
    local repo="$1"
    local tag="$2"
    local dest="$3"
    echo "==> Fetching $repo ($tag)..."
    git clone --depth 1 --branch "$tag" --quiet "$repo" "$dest"
}

# ---------------------------------------------------------------------------
# 1. zlib (static)
# ---------------------------------------------------------------------------
clone_tag "https://github.com/madler/zlib.git" "$ZLIB_TAG" "$SRC_DIR/zlib"
(
    cd "$SRC_DIR/zlib"
    make -f win32/Makefile.gcc -j"$JOBS" \
        CC="$CC" AR="$AR" RC="$WINDRES" STRIP="$STRIP" \
        CFLAGS="-O2 -pipe -ffunction-sections -fdata-sections" \
        libz.a
    cp -f libz.a "$PREFIX/lib/libz.a"
    cp -f zlib.h zconf.h "$PREFIX/include/"
    cat > "$PREFIX/lib/pkgconfig/zlib.pc" <<EOF
prefix=$PREFIX
exec_prefix=\${prefix}
libdir=\${exec_prefix}/lib
includedir=\${prefix}/include

Name: zlib
Description: zlib compression library
Version: ${ZLIB_TAG#v}
Libs: -L\${libdir} -lz
Cflags: -I\${includedir}
EOF
)

# ---------------------------------------------------------------------------
# 2. nv-codec-headers (header-only, enables NVDEC / CUVID on NVIDIA GPUs)
# ---------------------------------------------------------------------------
clone_tag "https://github.com/FFmpeg/nv-codec-headers.git" "$NV_CODEC_HEADERS_TAG" "$SRC_DIR/nv-codec-headers"
(
    cd "$SRC_DIR/nv-codec-headers"
    make install PREFIX="$PREFIX"
)

# ---------------------------------------------------------------------------
# 3. dav1d (static, fast software AV1 decoder)
# ---------------------------------------------------------------------------
clone_tag "https://github.com/videolan/dav1d.git" "$DAV1D_TAG" "$SRC_DIR/dav1d"
(
    meson setup "$WORK_DIR/build-dav1d" "$SRC_DIR/dav1d" \
        --cross-file="$CROSS_FILE" \
        --prefix="$PREFIX" \
        --libdir=lib \
        --buildtype=release \
        --default-library=static \
        -Denable_asm=true \
        -Denable_tools=false \
        -Denable_examples=false \
        -Denable_tests=false \
        -Denable_docs=false \
        -Dlogging=false
    ninja -C "$WORK_DIR/build-dav1d" -j"$JOBS" install
)

# ---------------------------------------------------------------------------
# 4. FFmpeg (shared DLLs + tiny dynamically-linked ffmpeg.exe)
#    Stripped of all encoders, network protocols, capture devices, ffplay,
#    ffprobe, docs, and unused filters/codecs/muxers.
# ---------------------------------------------------------------------------
clone_tag "https://github.com/FFmpeg/FFmpeg.git" "$FFMPEG_TAG" "$SRC_DIR/ffmpeg"
(
    mkdir -p "$WORK_DIR/build-ffmpeg"
    cd "$WORK_DIR/build-ffmpeg"

    DEMUXERS=(
        mov matroska avi flv live_flv mpegts mpegtsraw mpegps mpegvideo
        asf asf_o ogg wav mp3 aac flac ivf
        h264 hevc av1 m4v mxf dv rm nut caf aiff ape wv tta
        image2 image2pipe mjpeg gif apng image_webp_pipe image_png_pipe image_jpeg_pipe
        rawvideo concat
        pcm_s16le pcm_s16be pcm_s24le pcm_s24be pcm_s32le pcm_s32be
        pcm_f32le pcm_f32be pcm_u8 pcm_alaw pcm_mulaw
    )

    MUXERS=(
        mp4 mov matroska webm avi flv mpegts mpeg1system mpeg2vob mpeg2svcd
        asf ogg ogv tgp tg2 m4v ipod null
    )

    DECODERS=(
        # Modern & common video codecs
        h264 hevc vp8 vp9 av1 libdav1d
        mpeg4 mpeg2video mpeg1video
        msmpeg4v1 msmpeg4v2 msmpeg4v3
        wmv1 wmv2 wmv3 vc1
        flv h263 h263i h263p theora
        mjpeg mjpegb png webp gif bmp
        prores dnxhd ffv1 utvideo huffyuv lagarith dvvideo rawvideo v210 cfhd
        svq3 rv40 qtrle tscc zmbv
        # Hardware-accelerated CUVID decoders (dynamic NVIDIA driver loading)
        h264_cuvid hevc_cuvid vp8_cuvid vp9_cuvid av1_cuvid mpeg4_cuvid mpeg2_cuvid vc1_cuvid
        # Modern & common audio codecs
        aac aac_latm opus vorbis
        mp3 mp3float mp2 mp2float mp1 mp1float
        flac alac ac3 eac3 dca truehd mlp
        wmav1 wmav2 wmapro wmalossless
        amrnb amrwb nellymoser speex
        ape wavpack tta cook ra_144 ra_288 qcelp qdm2
        # PCM & ADPCM families
        pcm_s8 pcm_s8_planar pcm_u8
        pcm_s16le pcm_s16be pcm_s16le_planar pcm_s16be_planar
        pcm_u16le pcm_u16be
        pcm_s24le pcm_s24be pcm_s24le_planar pcm_s24daud
        pcm_s32le pcm_s32be pcm_s32le_planar
        pcm_f32le pcm_f32be pcm_f64le pcm_f64be
        pcm_alaw pcm_mulaw pcm_dvd pcm_bluray
        adpcm_ms adpcm_ima_wav adpcm_ima_qt adpcm_swf adpcm_yamaha adpcm_adx
    )

    HWACCELS=(
        h264_d3d11va h264_d3d11va2 h264_dxva2 h264_nvdec
        hevc_d3d11va hevc_d3d11va2 hevc_dxva2 hevc_nvdec
        vp9_d3d11va vp9_d3d11va2 vp9_dxva2 vp9_nvdec
        av1_d3d11va av1_d3d11va2 av1_dxva2 av1_nvdec
        mpeg2_d3d11va mpeg2_d3d11va2 mpeg2_dxva2 mpeg2_nvdec
        vc1_d3d11va vc1_d3d11va2 vc1_dxva2 vc1_nvdec
        wmv3_d3d11va wmv3_d3d11va2 wmv3_dxva2 wmv3_nvdec
        vp8_nvdec mpeg4_nvdec mjpeg_nvdec
    )

    # Minimal libavfilter set for Konus multi-track audio mixing (amix/alimiter/aresample/aformat)
    # and mpv/ffmpeg internal graph scaffolding.
    FILTERS=(
        abuffer abuffersink aformat aresample amix alimiter
        anull anullsrc anullsink acopy asetpts atrim volume pan channelsplit amerge
        buffer buffersink format null copy scale setpts trim fps transpose hflip vflip
    )

    join_csv() { local IFS=,; echo "$*"; }

    "$SRC_DIR/ffmpeg/configure" \
        --prefix="$PREFIX" \
        --arch=x86_64 \
        --target-os=mingw32 \
        --cross-prefix="${TARGET}-" \
        --cc="$CC" \
        --cxx="$CXX" \
        --pkg-config="$PKG_CONFIG" \
        --enable-gpl \
        --enable-version3 \
        --enable-shared \
        --disable-static \
        --disable-debug \
        --disable-doc \
        --disable-htmlpages \
        --disable-manpages \
        --disable-podpages \
        --disable-txtpages \
        --enable-ffmpeg \
        --disable-ffplay \
        --disable-ffprobe \
        --disable-avdevice \
        --disable-network \
        --disable-autodetect \
        --disable-pthreads \
        --enable-w32threads \
        --enable-zlib \
        --enable-libdav1d \
        --enable-ffnvcodec \
        --enable-d3d11va \
        --enable-dxva2 \
        --enable-nvdec \
        --enable-cuvid \
        --disable-everything \
        --enable-protocol=file,pipe \
        --enable-parsers \
        --enable-bsfs \
        --enable-demuxer="$(join_csv "${DEMUXERS[@]}")" \
        --enable-muxer="$(join_csv "${MUXERS[@]}")" \
        --enable-decoder="$(join_csv "${DECODERS[@]}")" \
        --enable-hwaccel="$(join_csv "${HWACCELS[@]}")" \
        --enable-filter="$(join_csv "${FILTERS[@]}")" \
        --extra-cflags="-O2 -pipe -I$PREFIX/include -D_WIN32_WINNT=0x0A00 -DWINVER=0x0A00" \
        --extra-ldflags="-L$PREFIX/lib -static-libgcc"

    make -j"$JOBS"
    make install
)

# ---------------------------------------------------------------------------
# 5. Minimal static font/text stack required by mpv's mandatory libass dependency
#    (Konus sets sub=no / osd-level=0, so optimize these with -Os for minimal size)
# ---------------------------------------------------------------------------
clone_tag "https://github.com/freetype/freetype.git" "$FREETYPE_TAG" "$SRC_DIR/freetype"
(
    meson setup "$WORK_DIR/build-freetype" "$SRC_DIR/freetype" \
        --cross-file="$CROSS_FILE" \
        --prefix="$PREFIX" \
        --libdir=lib \
        --buildtype=minsize \
        --default-library=static \
        -Dbrotli=disabled \
        -Dbzip2=disabled \
        -Dharfbuzz=disabled \
        -Dpng=disabled \
        -Dzlib=enabled \
        -Dtests=disabled \
        -Derror_strings=false
    ninja -C "$WORK_DIR/build-freetype" -j"$JOBS" install
)

clone_tag "https://github.com/fribidi/fribidi.git" "$FRIBIDI_TAG" "$SRC_DIR/fribidi"
(
    meson setup "$WORK_DIR/build-fribidi" "$SRC_DIR/fribidi" \
        --cross-file="$CROSS_FILE" \
        --prefix="$PREFIX" \
        --libdir=lib \
        --buildtype=minsize \
        --default-library=static \
        -Ddeprecated=false \
        -Ddocs=false \
        -Dbin=false \
        -Dtests=false
    ninja -C "$WORK_DIR/build-fribidi" -j"$JOBS" install
)

clone_tag "https://github.com/harfbuzz/harfbuzz.git" "$HARFBUZZ_TAG" "$SRC_DIR/harfbuzz"
(
    meson setup "$WORK_DIR/build-harfbuzz" "$SRC_DIR/harfbuzz" \
        --cross-file="$CROSS_FILE" \
        --prefix="$PREFIX" \
        --libdir=lib \
        --buildtype=minsize \
        --default-library=static \
        -Dglib=disabled \
        -Dgobject=disabled \
        -Dcairo=disabled \
        -Dchafa=disabled \
        -Dpng=disabled \
        -Dzlib=disabled \
        -Dicu=disabled \
        -Dgraphite=disabled \
        -Dgraphite2=disabled \
        -Dfreetype=disabled \
        -Dgdi=disabled \
        -Ddirectwrite=disabled \
        -Dcoretext=disabled \
        -Draster=disabled \
        -Dvector=disabled \
        -Dgpu=disabled \
        -Dgpu_demo=disabled \
        -Dsubset=disabled \
        -Dtests=disabled \
        -Dintrospection=disabled \
        -Ddocs=disabled \
        -Dutilities=disabled \
        -Dbenchmark=disabled \
        -Dwith_libstdcxx=false
    ninja -C "$WORK_DIR/build-harfbuzz" -j"$JOBS" install
)

clone_tag "https://github.com/libass/libass.git" "$LIBASS_TAG" "$SRC_DIR/libass"
(
    meson setup "$WORK_DIR/build-libass" "$SRC_DIR/libass" \
        --cross-file="$CROSS_FILE" \
        --prefix="$PREFIX" \
        --libdir=lib \
        --buildtype=minsize \
        --default-library=static \
        -Dfontconfig=disabled \
        -Ddirectwrite=enabled \
        -Dcoretext=disabled \
        -Dlibunibreak=disabled \
        -Dasm=disabled \
        -Dtest=disabled \
        -Dcompare=disabled \
        -Dprofile=disabled \
        -Dfuzz=disabled \
        -Dcheckasm=disabled
    ninja -C "$WORK_DIR/build-libass" -j"$JOBS" install
)

# ---------------------------------------------------------------------------
# 6. libplacebo (static, OpenGL-only: no Vulkan, no shaderc, no glslang, no lcms)
# ---------------------------------------------------------------------------
clone_tag "https://github.com/haasn/libplacebo.git" "$LIBPLACEBO_TAG" "$SRC_DIR/libplacebo"
(
    cd "$SRC_DIR/libplacebo"
    # Initialize the submodules required for OpenGL rendering, float parsing, and Vulkan stub headers.
    git submodule update --init --depth 1 --quiet 3rdparty/glad 3rdparty/fast_float 3rdparty/Vulkan-Headers
)
(
    meson setup "$WORK_DIR/build-libplacebo" "$SRC_DIR/libplacebo" \
        --cross-file="$CROSS_FILE" \
        --prefix="$PREFIX" \
        --libdir=lib \
        --buildtype=release \
        --default-library=static \
        -Dopengl=enabled \
        -Dgl-proc-addr=enabled \
        -Dvulkan=disabled \
        -Dd3d11=disabled \
        -Dshaderc=disabled \
        -Dglslang=disabled \
        -Dlcms=disabled \
        -Ddovi=disabled \
        -Dlibdovi=disabled \
        -Dunwind=disabled \
        -Dxxhash=disabled \
        -Ddemos=false \
        -Dtests=false \
        -Dbench=false \
        -Dfuzz=false
    ninja -C "$WORK_DIR/build-libplacebo" -j"$JOBS" install
    # libplacebo's convert.cc uses std::from_chars/to_chars from libstdc++; pass the
    # exact static archive path so Meson cannot rewrite it to dynamic libstdc++-6.dll.
    LIBSTDCXX_A="$($CXX -print-file-name=libstdc++.a)"
    sed -i "s|^Libs: \(.*\)|Libs: \1 ${LIBSTDCXX_A}|" "$PREFIX/lib/pkgconfig/libplacebo.pc"
)

# ---------------------------------------------------------------------------
# 7. libmpv (shared libmpv-2.dll linked against our shared FFmpeg DLLs)
#    Keeps OpenGL render API, WASAPI audio, D3D11VA/DXVA2/NVDEC hwaccel,
#    and native Win32 threads. Strips CLI player, Lua, JS, Vulkan, D3D11 VO,
#    shaderc, spirv-cross, DVD/Blu-ray, VapourSynth, curl, etc.
# ---------------------------------------------------------------------------
clone_tag "https://github.com/mpv-player/mpv.git" "$MPV_TAG" "$SRC_DIR/mpv"
# Upstream mpv only compiles d3d11_helpers.c when d3d11/angle/vulkan is enabled,
# yet vf_d3d11vpp.c (enabled by d3d-hwaccel) calls mp_params_to_dxgi_colorspace
# and d3d11_get_csp_name from d3d11_helpers.c. Include it for d3d-hwaccel builds.
python3 - "$SRC_DIR/mpv/meson.build" <<'PYEOF'
import sys
path = sys.argv[1]
text = open(path, "r", encoding="utf-8").read()
needle = "    sources += files('video/d3d.c',\n                     'video/filter/vf_d3d11vpp.c')"
replacement = (
    "    sources += files('video/d3d.c',\n"
    "                     'video/filter/vf_d3d11vpp.c')\n"
    "    if not (features['d3d11'] or features['egl-angle-win32'] or (features['vulkan'] and win32))\n"
    "        sources += files('video/out/gpu/d3d11_helpers.c')\n"
    "        features += {'dxgi-debug-d3d11': false}\n"
    "    endif"
)
if needle in text:
    open(path, "w", encoding="utf-8").write(text.replace(needle, replacement, 1))
PYEOF
(
    meson setup "$WORK_DIR/build-mpv" "$SRC_DIR/mpv" \
        --cross-file="$CROSS_FILE" \
        --prefix="$PREFIX" \
        --libdir=lib \
        --buildtype=release \
        -Dcplayer=false \
        -Dlibmpv=true \
        -Dtests=false \
        -Dbuild-date=false \
        -Dwin32-threads=enabled \
        -Dzlib=enabled \
        -Dwasapi=enabled \
        -Dgl=enabled \
        -Dplain-gl=enabled \
        -Dgl-win32=enabled \
        -Dgl-dxinterop=enabled \
        -Dgl-dxinterop-d3d9=enabled \
        -Dd3d-hwaccel=enabled \
        -Dd3d9-hwaccel=enabled \
        -Dcuda-hwaccel=enabled \
        -Dcuda-interop=enabled \
        -Dd3d11=disabled \
        -Ddirect3d=disabled \
        -Dvulkan=disabled \
        -Dshaderc=disabled \
        -Dspirv-cross=disabled \
        -Degl=disabled \
        -Degl-angle=disabled \
        -Degl-angle-lib=disabled \
        -Degl-angle-win32=disabled \
        -Dvaapi=disabled \
        -Damf=disabled \
        -Dlua=disabled \
        -Djavascript=disabled \
        -Dlcms2=disabled \
        -Dlibbluray=disabled \
        -Ddvdnav=disabled \
        -Dcdda=disabled \
        -Dvapoursynth=disabled \
        -Drubberband=disabled \
        -Duchardet=disabled \
        -Dlibarchive=disabled \
        -Dzimg=disabled \
        -Dlibavdevice=disabled \
        -Dlibcurl=disabled \
        -Diconv=disabled \
        -Djpeg=disabled \
        -Dsdl2-audio=disabled \
        -Dsdl2-video=disabled \
        -Dsdl2-gamepad=disabled \
        -Dopenal=disabled \
        -Dsixel=disabled \
        -Dcaca=disabled \
        -Dwin32-smtc=disabled \
        -Dsubrandr=disabled \
        -Dmanpage-build=disabled \
        -Dhtml-build=disabled \
        -Dpdf-build=disabled
    ninja -C "$WORK_DIR/build-mpv" -j"$JOBS" install
)

# ---------------------------------------------------------------------------
# 8. Stage runtime binaries, strip debug symbols, and run strict verification
# ---------------------------------------------------------------------------
echo "==> Staging and stripping Windows binaries..."
cp -f "$PREFIX/bin/ffmpeg.exe" "$BUNDLE_DIR/ffmpeg.exe"
cp -f "$PREFIX/bin"/avcodec-*.dll "$BUNDLE_DIR/"
cp -f "$PREFIX/bin"/avformat-*.dll "$BUNDLE_DIR/"
cp -f "$PREFIX/bin"/avutil-*.dll "$BUNDLE_DIR/"
cp -f "$PREFIX/bin"/avfilter-*.dll "$BUNDLE_DIR/"
cp -f "$PREFIX/bin"/swresample-*.dll "$BUNDLE_DIR/"
cp -f "$PREFIX/bin"/swscale-*.dll "$BUNDLE_DIR/"

if [ -f "$PREFIX/bin/libmpv-2.dll" ]; then
    cp -f "$PREFIX/bin/libmpv-2.dll" "$BUNDLE_DIR/libmpv-2.dll"
elif [ -f "$PREFIX/bin/mpv-2.dll" ]; then
    cp -f "$PREFIX/bin/mpv-2.dll" "$BUNDLE_DIR/libmpv-2.dll"
else
    echo "ERROR: libmpv-2.dll not found in $PREFIX/bin" >&2
    ls -la "$PREFIX/bin" >&2
    exit 1
fi

"$STRIP" --strip-unneeded "$BUNDLE_DIR"/*.dll "$BUNDLE_DIR/ffmpeg.exe"

echo "==> Verifying DLL imports (no unexpected MinGW or third-party runtime DLLs)..."
python3 - "$BUNDLE_DIR" "$OBJDUMP" <<'PYEOF'
import os, re, subprocess, sys

bundle_dir, objdump = sys.argv[1], sys.argv[2]
bundled = {f.lower() for f in os.listdir(bundle_dir) if f.lower().endswith((".dll", ".exe"))}

# Built-in Windows system DLLs present on Windows 10/11 x64.
system_dlls = {
    "advapi32.dll", "avrt.dll", "bcrypt.dll", "cfgmgr32.dll", "comctl32.dll",
    "comdlg32.dll", "crypt32.dll", "d3d9.dll", "d3d11.dll", "dbghelp.dll",
    "dwmapi.dll", "dwrite.dll", "dxgi.dll", "dxva2.dll", "evr.dll", "gdi32.dll",
    "imm32.dll", "kernel32.dll", "ksuser.dll", "mfplat.dll", "mmdevapi.dll",
    "msvcrt.dll", "ntdll.dll", "ole32.dll", "oleaut32.dll", "opengl32.dll",
    "powrprof.dll", "propsys.dll", "rpcrt4.dll", "secur32.dll", "setupapi.dll",
    "shcore.dll", "shell32.dll", "shlwapi.dll", "ucrtbase.dll", "user32.dll",
    "usp10.dll", "uxtheme.dll", "version.dll", "winmm.dll", "winspool.drv",
    "ws2_32.dll",
}

errors = []
ffmpeg_imports = set()

for fname in sorted(os.listdir(bundle_dir)):
    if not fname.lower().endswith((".dll", ".exe")):
        continue
    path = os.path.join(bundle_dir, fname)
    out = subprocess.check_output([objdump, "-p", path], text=True, errors="replace")
    imports = sorted(set(re.findall(r"DLL Name:\s+(\S+)", out)))
    print(f"  {fname}: {', '.join(imports)}")
    for imp in imports:
        low = imp.lower()
        if fname.lower() == "ffmpeg.exe":
            ffmpeg_imports.add(low)
        if low in bundled or low in system_dlls or low.startswith("api-ms-win-"):
            continue
        errors.append(f"{fname} imports unexpected DLL: {imp}")

if not any(x.startswith("avformat-") for x in ffmpeg_imports):
    errors.append("ffmpeg.exe is not dynamically linked against shared avformat-*.dll")
if not any(x.startswith("avcodec-") for x in ffmpeg_imports):
    errors.append("ffmpeg.exe is not dynamically linked against shared avcodec-*.dll")

# Verify every mpv_* symbol Konus loads dynamically in src/mpv_ffi.rs is exported.
required_mpv_syms = [
    "mpv_create", "mpv_initialize", "mpv_terminate_destroy", "mpv_free",
    "mpv_error_string", "mpv_set_option_string", "mpv_set_property",
    "mpv_set_property_async", "mpv_set_property_string", "mpv_get_property",
    "mpv_get_property_string", "mpv_command", "mpv_command_async",
    "mpv_wait_event", "mpv_set_wakeup_callback", "mpv_observe_property",
    "mpv_hook_add", "mpv_hook_continue", "mpv_render_context_create",
    "mpv_render_context_set_update_callback", "mpv_render_context_update",
    "mpv_render_context_render", "mpv_render_context_report_swap",
    "mpv_render_context_free", "mpv_stream_cb_add_ro",
]
mpv_out = subprocess.check_output(
    [objdump, "-p", os.path.join(bundle_dir, "libmpv-2.dll")],
    text=True,
    errors="replace",
)
missing_syms = [s for s in required_mpv_syms if not re.search(rf"\b{re.escape(s)}\b", mpv_out)]
if missing_syms:
    errors.append(f"libmpv-2.dll missing required exports: {', '.join(missing_syms)}")

if errors:
    print("VERIFICATION FAILED:", file=sys.stderr)
    for err in errors:
        print(f"  - {err}", file=sys.stderr)
    sys.exit(1)

print("  All DLL imports and libmpv exports verified OK.")
PYEOF

cat > "$OUT_DIR/DEPS_VERSIONS.txt" <<EOF
Konus Windows x64 Slim Runtime Dependencies
===========================================
Built on (UTC): $(date -u +"%Y-%m-%dT%H:%M:%SZ")
Toolchain: $CC ($($CC -dumpversion))

Component Versions:
  mpv              : $MPV_TAG
  FFmpeg           : $FFMPEG_TAG (shared DLLs + thin ffmpeg.exe)
  libplacebo       : $LIBPLACEBO_TAG (static, OpenGL-only)
  dav1d            : $DAV1D_TAG (static, AV1 software decoder)
  libass           : $LIBASS_TAG (static)
  FreeType         : $FREETYPE_TAG (static)
  FriBidi          : $FRIBIDI_TAG (static)
  HarfBuzz         : $HARFBUZZ_TAG (static)
  zlib             : $ZLIB_TAG (static)
  nv-codec-headers : $NV_CODEC_HEADERS_TAG (header-only, NVIDIA NVDEC/CUVID)
EOF
cp -f "$OUT_DIR/DEPS_VERSIONS.txt" "$BUNDLE_DIR/DEPS_VERSIONS.txt"

ZIP_PATH="$OUT_DIR/konus-deps-win64.zip"
rm -f "$ZIP_PATH"
(
    cd "$BUNDLE_DIR"
    zip -9 -q "$ZIP_PATH" ./*
)

(
    cd "$OUT_DIR"
    sha256sum konus-deps-win64.zip DEPS_VERSIONS.txt > SHA256SUMS.txt
)

echo ""
echo "==> Final Windows x64 runtime bundle sizes:"
ls -lh "$BUNDLE_DIR"
du -sh "$BUNDLE_DIR"
ls -lh "$ZIP_PATH"
