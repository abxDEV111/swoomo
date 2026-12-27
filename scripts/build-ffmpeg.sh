#!/usr/bin/env bash
# Builds FFmpeg with x264 (which makes it GPL), OpenH264, and dav1d, which reads
# AV1, for glibc 2.17, in a container.
# Makes two static builds, because only one may depend on the graphics library:
#   .deps/sw   software encoders only
#   .deps/va   the same, plus VAAPI, which needs libva.so.2 and libdrm.so.2
# Needs docker. Takes a few minutes the first time.
set -euo pipefail
# Always the same one, so that a build of tomorrow is like that of today.
IMAGE=quay.io/pypa/manylinux2014_x86_64@sha256:f3ba30ce0e39cd5ace96fe94e47cb9c4218e99eb1bb51610ae7a13554759d6cd

if [ "${1:-}" != --inside ]; then
  cd "$(dirname "$0")/.."
  mkdir -p .deps/src
  get() { # name, sha256, url
    if [ ! -f ".deps/src/$1" ]; then curl -fsSL -o ".deps/src/$1.part" "$3" && mv ".deps/src/$1.part" ".deps/src/$1"; fi
    echo "$2  .deps/src/$1" | sha256sum -c --quiet
  }
  get ffmpeg.tar.xz 1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433 https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz &
  get openh264.tar.gz 5178775c8b440073e70920e97d195efff721c0e56d0a78cc82c919e95d54924d https://github.com/cisco/openh264/archive/refs/tags/v2.7.0.tar.gz &
  get x264.tar.gz cd71a7515b0e9a012e1ac9b1f8415bebcaf6fc97d4db32286642ac4c0fbe24f9 https://code.videolan.org/videolan/x264/-/archive/b35605ace3ddf7c1a5d67a2eb553f034aef41d55/x264-b35605ace3ddf7c1a5d67a2eb553f034aef41d55.tar.gz &
  get dav1d.tar.xz ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e https://downloads.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz &
  get libva.tar.gz f21152a2170edda9d1c4dd463d52eaf62b553e83e553c0a946654523cca86d5e https://github.com/intel/libva/archive/refs/tags/2.14.0.tar.gz &
  get nasm.tar.xz 1412a1c760bbd05db026b6c0d1657affd6631cd0a63cddb6f73cc6d4aa616148 https://www.nasm.us/pub/nasm/releasebuilds/2.16.03/nasm-2.16.03.tar.xz &
  get nvcodec.tar.gz 62b30ab37e4e9be0d0c5b37b8fee4b094e38e570984d56e1135a6b6c2c164c9f https://github.com/FFmpeg/nv-codec-headers/releases/download/n12.1.14.0/nv-codec-headers-12.1.14.0.tar.gz &
  for job in $(jobs -p); do wait "$job"; done
  exec docker run --rm -v "$PWD/.deps:/deps" -v "$PWD/scripts/build-ffmpeg.sh:/build.sh:ro" \
    -e OWNER="$(id -u):$(id -g)" $IMAGE bash /build.sh --inside
fi

trap 'chown -R "$OWNER" /deps/bin /deps/sw /deps/va /deps/log 2>/dev/null || true' EXIT
rm -rf /deps/sw /deps/va; mkdir -p /deps/log /b; cd /b
run() { local log=/deps/log/$1.log; shift; "$@" >"$log" 2>&1 || { echo "failed: $log"; tail -25 "$log"; return 1; }; }
unpack() { mkdir -p "$1"; tar xf "/deps/src/$2" -C "$1" --strip-components=1; }
unpack nasm nasm.tar.xz & unpack openh264 openh264.tar.gz & unpack x264 x264.tar.gz & unpack libva libva.tar.gz &
unpack nvcodec nvcodec.tar.gz & unpack dav1d dav1d.tar.xz & unpack ffmpeg ffmpeg.tar.xz &
( run tools bash -c 'yum -y -q install libdrm-devel && pipx run --help >/dev/null 2>&1; python3.12 -m venv /venv && /venv/bin/pip -q install meson ninja' ) & tools=$!
wait $tools; wait

build_nasm() { cd /b/nasm && ./configure --prefix=/usr/local && make -j4 && make install && mkdir -p /deps/bin && cp /usr/local/bin/nasm /deps/bin/; }
build_nv() { make -C /b/nvcodec PREFIX=/opt/nv install; }
build_va() { cd /b/libva && PATH=/venv/bin:$PATH meson setup out --prefix=/opt/va --libdir=lib -Dwith_x11=no -Dwith_glx=no -Dwith_wayland=no && /venv/bin/ninja -C out install; }
run nasm build_nasm & a=$!; run nvcodec build_nv & b=$!; run libva build_va & c=$!
wait $a; wait $b; wait $c

build_x264() { cd /b/x264 && ./configure --prefix=/opt/x264 --enable-static --enable-pic --disable-cli --disable-opencl --bit-depth=8 --chroma-format=420 && make -j4 && make install; }
build_dav1d() {
  cd /b/dav1d && PATH=/venv/bin:$PATH meson setup out --prefix=/opt/dav1d --libdir=lib --buildtype=release --default-library=static \
    -Denable_tools=false -Denable_tests=false && /venv/bin/ninja -C out install
}
run openh264 make -C openh264 -j4 PREFIX=/opt/h264 BUILDTYPE=Release install-static & a=$!; run x264 build_x264 & b=$!; run dav1d build_dav1d & c=$!
wait $a; wait $b; wait $c

# R17, A3. What videos and music can have inside. FFmpeg itself reads all of
# them, except AV1.
FILMS=h264,hevc,vp8,vp9,libdav1d,mpeg4,mpeg1video,mpeg2video,h263,vc1,theora,prores,dnxhd,cfhd,dvvideo,mjpeg,svq1,svq3,msmpeg4v2,msmpeg4v3,qtrle,png,rawvideo,ffv1,utvideo,huffyuv,ffvhuff
SOUNDS=aac,mp3,mp2,opus,vorbis,flac,alac,ac3,eac3,dca,truehd,amrnb,amrwb,adpcm_ima_qt,adpcm_ima_wav,adpcm_ms,pcm_u8,pcm_s8,pcm_alaw,pcm_mulaw,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_s32be,pcm_f32le,pcm_f32be,pcm_f64le,pcm_bluray

ffmpeg() { # variant, extra pkg-config path, extra options...
  local name=$1 pc=$2; shift 2
  mkdir -p "/b/$name" && cd "/b/$name"
  PKG_CONFIG_PATH=/opt/h264/lib/pkgconfig:/opt/x264/lib/pkgconfig:/opt/dav1d/lib/pkgconfig:/opt/nv/lib/pkgconfig:$pc ../ffmpeg/configure \
    --prefix="/deps/$name" --pkg-config-flags=--static --enable-static --disable-shared --enable-pic \
    --disable-autodetect --disable-everything --disable-doc --disable-network --disable-debug \
    --enable-gpl --enable-libx264 --enable-libopenh264 --enable-libdav1d --enable-ffnvcodec --enable-nvenc --enable-zlib \
    --enable-encoder=libx264,libopenh264,mjpeg,utvideo,ffv1,flac,aac,pcm_s16le,rawvideo,png,h264_nvenc,hevc_nvenc \
    --enable-decoder=$FILMS,$SOUNDS \
    --enable-parser=h264,hevc,vp8,vp9,av1,mpeg4video,mpegvideo,vc1,dnxhd,mjpeg,png,aac,mpegaudio,opus,vorbis,flac,ac3,dca,mlp \
    --enable-muxer=matroska,mp4,mov,null,rawvideo,wav,image2,framecrc \
    --enable-demuxer=matroska,mov,rawvideo,flac,wav,image2,mp3,ogg,aac,aiff \
    --enable-bsf=extract_extradata,h264_mp4toannexb,hevc_mp4toannexb,h264_metadata,dump_extradata,aac_adtstoasc \
    --enable-protocol=file,pipe,fd \
    --enable-filter=scale,format,null,anull,loop,fps,trim,setpts,color,testsrc2,sine,aresample,aformat,amix,atrim,asetpts,psnr,ssim,crop,transpose,hflip,vflip,rotate,bwdif,setparams \
    --enable-indev=lavfi "$@"
  make -j4 && make install
}
run ffmpeg-sw ffmpeg sw "" & a=$!
run ffmpeg-va ffmpeg va /opt/va/lib/pkgconfig --enable-vaapi --enable-libdrm \
  --enable-encoder=h264_vaapi,hevc_vaapi --enable-filter=hwupload,hwmap,hwdownload,scale_vaapi & b=$!
wait $a; wait $b
/deps/sw/bin/ffmpeg -hide_banner -L | head -3
for v in sw va; do
  echo "$v needs: $(objdump -p /deps/$v/bin/ffmpeg | awk '/NEEDED/{print $2}' | tr '\n' ' ')newest glibc: $(objdump -T /deps/$v/bin/ffmpeg | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1)"
done
