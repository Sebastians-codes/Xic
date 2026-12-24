#!/usr/bin/env bash
# How true each encoder keeps 40 pictures at a rate (PSNR against exactly what
# it was given), and whether what it wrote can be read at all. After cost.py,
# which makes the pictures.
#   quality.sh WORK
set -euo pipefail
cd "${1:?usage: quality.sh WORK}"
raw=(-f rawvideo -pix_fmt nv12 -s 2560x1600 -r 60)
gpu=(-init_hw_device vulkan=vk:0 -filter_hw_device vk)
run() { ffmpeg -nostdin -hide_banner -loglevel error -y "$@"; }
# Not with libplacebo, which here took red for blue.
run -f rawvideo -pix_fmt bgr0 -s 2560x1600 -r 60 -i src.bgr0 \
    -vf "scale=out_color_matrix=bt709:out_range=tv,format=nv12" -f rawvideo ref.nv12
for codec in h264_vulkan hevc_vulkan av1_vulkan h264_nvenc hevc_nvenc av1_nvenc; do
    for rate in 20 40 60; do
        case $codec in
        *_vulkan) how=(-vf hwupload -c:v "$codec" -rc_mode cbr) ;;
        *) how=(-c:v "$codec" -preset p4 -tune ll -rc cbr) ;;
        esac
        run "${gpu[@]}" "${raw[@]}" -i ref.nv12 "${how[@]}" -b:v "${rate}M" -g 60 -bf 0 -f matroska q.mkv
        # Decoded to raw first: psnr pairs by time, and Matroska rounds it.
        errors=$(ffmpeg -nostdin -hide_banner -loglevel error -y -i q.mkv -pix_fmt nv12 \
            -fps_mode passthrough -f rawvideo dec.nv12 2>&1 | grep -c . || true)
        said=$(ffmpeg -nostdin -hide_banner "${raw[@]}" -i dec.nv12 "${raw[@]}" -i ref.nv12 \
            -lavfi psnr -f null - 2>&1 || true)
        mbit=$(($(stat -c %s q.mkv) * 8 * 60 / 40 / 1000000))
        echo "$codec asked $rate got $mbit Mbit/s:" \
            "$(grep -oE 'average:[0-9.a-z]+ min:[0-9.a-z]+' <<<"$said" || echo 'no picture')," \
            "$(($(stat -c %s dec.nv12) / 6144000)) of 40 decoded, $errors errors"
    done
done
rm -f q.mkv ref.nv12 dec.nv12
