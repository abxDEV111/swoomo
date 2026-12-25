#!/usr/bin/env bash
# R17. Made the videos in this folder, with the FFmpeg of Ubuntu 22.04. Our own
# reads these formats, but cannot write them. Each picture has its number as 16
# bars, dark for 0 and light for 1, and a beep marks each second.
set -euo pipefail
cd "$(dirname "$0")"
bars="nullsrc=s=16x2:r=30:d=2.5,format=yuv420p,geq=lum='16+219*mod(floor(N/pow(2\,X))\,2)':cb=128:cr=128,scale=320:180:flags=neighbor,setsar=1"
beeps="aevalsrc='0.5*sin(2*PI*1000*t)*lt(mod(t\,1)\,0.05)':s=48000:d=2.5"
video() { ffmpeg -hide_banner -nostdin -loglevel error -y -f lavfi -i "$bars" -f lavfi -i "$beeps" -bitexact "$@"; }
video -c:v libvpx-vp9 -crf 40 -b:v 0 -deadline good -cpu-used 4 -c:a libopus -b:a 32k vp9-opus.webm
video -c:v libaom-av1 -crf 50 -b:v 0 -cpu-used 8 -c:a libopus -b:a 32k av1-opus.webm
video -c:v libx265 -x265-params log-level=error -tag:v hvc1 -c:a aac -b:a 48k hevc-aac.mp4
video -c:v mpeg4 -bf 2 -q:v 16 -c:a libmp3lame -b:a 48k mpeg4-mp3.mp4
# Like GNOME's own recorder: into a pipe, so the file has no length and no list
# of whole pictures.
video -c:v libvpx -crf 30 -b:v 100k -deadline good -cpu-used 4 -g 1000 -c:a libvorbis -q:a 0 -f webm - | cat > vp8-vorbis.webm
