#!/usr/bin/env bash
# Cross-build the compact Windows FFmpeg on Linux with MinGW, make and nasm.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cache="${XDG_CACHE_HOME:-$HOME/.cache}/vi-radio-media"
out="$root/target/audio-tools"
mkdir -p "$cache" "$out/bin"
cd "$cache"
fetch() {
    local file=$1 url=$2 digest=$3
    if ! echo "$digest  $file" | sha256sum --check --status; then
        curl -fL --retry 2 "$url" -o "$file.part"
        echo "$digest  $file.part" | sha256sum --check
        mv "$file.part" "$file"
    fi
}
fetch ffmpeg-8.0.1.tar.xz https://ffmpeg.org/releases/ffmpeg-8.0.1.tar.xz 05ee0b03119b45c0bdb4df654b96802e909e0a752f72e4fe3794f487229e5a41
tar xf ffmpeg-8.0.1.tar.xz
cd ffmpeg-8.0.1
asm=()
command -v nasm >/dev/null || asm=(--disable-x86asm)
./configure --enable-cross-compile --target-os=mingw32 --arch=x86_64 \
    --cross-prefix=x86_64-w64-mingw32- --pkg-config=pkg-config "${asm[@]}" \
    --enable-shared --disable-static --disable-doc --disable-debug --disable-ffprobe \
    --disable-autodetect --enable-schannel --disable-avdevice \
    --disable-encoders --enable-encoder=pcm_s16le --disable-muxers --enable-muxer=pcm_s16le \
    --disable-decoders --enable-decoder='aac*,ac3*,alac,ape,atrac*,dca,dsd*,dst,eac3,flac,mlp,mp1*,mp2*,mp3*,opus,pcm*,adpcm*,speex,truehd,tta,vorbis,wavpack,wma*,amr*,gsm*,musepack*,nellymoser,qdm2,ra_*,cook,tak' \
    --disable-filters --enable-filter='abuffer,abuffersink,aformat,anull,aresample,atrim,buffer,buffersink,format,hflip,null,transpose,trim,vflip' \
    --disable-bsfs --disable-hwaccels --disable-vulkan
make -j"$(nproc)" ffmpeg.exe
cp ffmpeg.exe lib*/*-[0-9]*.dll "$out/bin/"
cp "$(x86_64-w64-mingw32-gcc -print-file-name=libwinpthread-1.dll)" "$out/bin/"
cp /usr/share/doc/mingw-w64-common/copyright "$out/MinGW-LICENSE.txt"
cp COPYING.LGPLv2.1 "$out/LICENSE"
