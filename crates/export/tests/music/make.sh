#!/usr/bin/env bash
# A3. Made the files in this folder, with the FFmpeg of Ubuntu 22.04: a tone of
# three seconds in every kind of file that people have their music in. Nobody
# else has any right in it.
set -euo pipefail
cd "$(dirname "$0")"
tone="aevalsrc='0.305*sin(2*PI*440*t)|0.305*sin(2*PI*440*t)':s=44100:d=3"
song() { ffmpeg -hide_banner -nostdin -loglevel error -y -f lavfi -i "$tone" "$@"; }
# With a picture, as most have one.
song -f lavfi -i "color=red:s=64x64:d=1" -map 0:a -map 1:v -frames:v 1 -c:v png -disposition:v attached_pic -c:a libmp3lame -b:a 48k -metadata title=Tone tone.mp3
song -c:a libvorbis -q:a 0 tone.ogg
song -c:a libopus -b:a 24k tone.opus
song -ar 16000 -ac 1 -c:a flac tone.flac
song -c:a aac -b:a 48k tone.m4a
song -c:a aac -b:a 48k tone.aac
song -ar 8000 -ac 1 tone.aiff
song -ar 8000 -c:a pcm_f32le tone.wav
