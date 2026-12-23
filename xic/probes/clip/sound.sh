#!/usr/bin/env bash
# Whether one program's sound can be recorded without another's: a PipeWire
# of its own (no devices, nothing heard), two programs playing 440 Hz and
# 1000 Hz into one silent sink, and a recorder linked to the first alone.
# No session manager runs in it, so this sets what one would: the ports.
#   sound.sh WORK
set -euo pipefail
work=${1:?usage: sound.sh WORK}
mkdir -p "$work"
XDG_RUNTIME_DIR=$(mktemp -d "${XDG_RUNTIME_DIR:?}/clip-sound.XXXXXX")
export XDG_RUNTIME_DIR PIPEWIRE_RUNTIME_DIR=$XDG_RUNTIME_DIR
unset DBUS_SESSION_BUS_ADDRESS
trap 'jobs -p | xargs -r kill 2>/dev/null; wait; rm -rf "$XDG_RUNTIME_DIR"' EXIT
cat >"$work/pw.conf" <<'C'
context.properties = { core.daemon = true core.name = pipewire-0 support.dbus = false }
context.spa-libs = {
  audio.convert.* = audioconvert/libspa-audioconvert
  support.* = support/libspa-support
}
context.modules = [
  { name = libpipewire-module-protocol-native } { name = libpipewire-module-client-node }
  { name = libpipewire-module-adapter } { name = libpipewire-module-link-factory }
  { name = libpipewire-module-metadata } { name = libpipewire-module-spa-node-factory }
  { name = libpipewire-module-access }
]
context.objects = [
  { factory = spa-node-factory args = { factory.name = support.node.driver node.name = clock
      node.group = pipewire.dummy priority.driver = 20000 } }
  { factory = adapter args = { factory.name = support.null-audio-sink node.name = speakers
      media.class = Audio/Sink audio.position = [ FL FR ] object.linger = true } }
]
C
for tone in game:440 chat:1000; do
    ffmpeg -loglevel error -y -f lavfi -i "sine=${tone#*:}:r=48000:d=15" -ac 2 "$work/${tone%:*}.wav"
done
pipewire -c "$work/pw.conf" >"$work/pw.log" 2>&1 &
sleep 1
for name in game chat; do
    pw-cat -p --target 0 -P "{ node.name=$name }" "$work/$name.wav" >"$work/$name.log" 2>&1 &
done
pw-cat -r --target 0 -P '{ node.name=clip }' --rate 48000 --channels 2 --format s16 "$work/clip.wav" \
    >"$work/clip.log" 2>&1 &
recorder=$!
sleep 1
id_of() { pw-dump | python3 -I -c 'import json, sys
for o in json.load(sys.stdin):
    if o.get("info") and o["info"].get("props", {}).get("node.name") == sys.argv[1]: print(o["id"])' "$1"; }
ports() {
    pw-cli set-param "$(id_of "$1")" PortConfig "{ direction: $2, mode: dsp, format: { mediaType: audio,
        mediaSubtype: raw, format: F32P, rate: 48000, channels: 2, position: [ FL, FR ] } }" >/dev/null
}
ports game Output
ports chat Output
ports clip Input
ports speakers Input
sleep 0.5
for side in FL FR; do
    pw-link "game:output_$side" "speakers:playback_$side"
    pw-link "chat:output_$side" "speakers:playback_$side"
    pw-link "game:output_$side" "clip:input_$side"
done
sleep 5
kill -INT "$recorder"
wait "$recorder" || true
for tone in 440 1000; do
    echo "$tone Hz: $(ffmpeg -hide_banner -ss 1 -t 2 -i "$work/clip.wav" \
        -af "bandpass=f=$tone:width_type=h:w=20,bandpass=f=$tone:width_type=h:w=20,volumedetect" -f null - 2>&1 |
        grep -o 'mean_volume.*')"
done
ls -l "$work/clip.wav" | cat
