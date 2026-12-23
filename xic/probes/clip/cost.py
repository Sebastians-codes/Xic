#!/usr/bin/env python3
"""What recording 60 pictures a second costs a game, with a stand-in for it.

    cost.py WORK [--load ROUNDS:HZ ...] [--seconds N] [WAY ...]

`load` (cargo build --release here first; CLIP_LOAD names the binary) draws as
a game does; beside it runs one WAY of recording, or nothing. Nothing is run
once more at the end. A run whose encoder made well under 60 pictures a second
is marked NOT VALID: it says nothing of what recording costs. ffmpeg's encoders stand in for ours: pictures
that stay on the GPU are turned into NV12 there and encoded at 40 Mbit/s,
which is the work a recorder of ours or an outside one would ask for. Every
way but `nothing` also has the plain copy xic makes for a capture. Nothing is
shown, and the session's compositor is not touched. WORK keeps the pictures
encoded (650 MB, made once).
"""
import argparse, os, pathlib, statistics, subprocess, time

SIZE, FPS, RATE = "2560x1600", 60, "40M"
WAYS = ["nothing", "copy", "h264_vulkan", "hevc_vulkan", "av1_vulkan",
        "h264_nvenc", "hevc_nvenc", "av1_nvenc", "hevc_nvenc+profile"]
QUERY = "utilization.gpu,utilization.encoder,clocks.gr,clocks.mem,power.draw,memory.used"


def pictures(work):
    path = work / "src.bgr0"
    if not path.exists():
        subprocess.run(
            ["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
             f"mandelbrot=s={SIZE}:r=60:start_scale=0.5:end_scale=0.05:end_pts=80:maxiter=400",
             "-frames:v", "40", "-vf", "hue=s=1.5,noise=alls=6:allf=t,format=bgr0",
             "-f", "rawvideo", str(path)], check=True)
    return path


def encoder(way, work):
    codec, _, profile = way.partition("+")
    head = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y"]
    source = ["-f", "rawvideo", "-pix_fmt", "bgr0", "-s", SIZE, "-r", str(FPS), "-i", str(pictures(work))]
    if codec.endswith("_vulkan"):
        device = ["-init_hw_device", "vulkan=gpu:0", "-filter_hw_device", "gpu"]
        chain = "hwupload,loop=-1:40,realtime,libplacebo=format=nv12:colorspace=bt709:range=tv"
        how = ["-rc_mode", "cbr"]
    else:
        device = ["-init_hw_device", "cuda=gpu", "-filter_hw_device", "gpu"]
        chain = "hwupload_cuda,loop=-1:40,realtime"
        how = ["-preset", "p4", "-tune", "ll", "-rc", "cbr"]
    command = head + device + source + ["-vf", chain, "-c:v", codec, "-b:v", RATE, "-g", "60", "-bf", "0",
                                        *how, "-progress", "pipe:1", "-f", "null", "-"]
    env = dict(os.environ)
    if profile:
        # The driver's own way round CUDA's lower memory clock, in a home of
        # this run's alone.
        rc = work / "home/.nv/nvidia-application-profiles-rc.d"
        rc.mkdir(parents=True, exist_ok=True)
        (rc / "10-clip").write_text(
            '{"rules": [{"pattern": {"feature": "procname", "matches": "ffmpeg"}, "profile": "clip"}],'
            ' "profiles": [{"name": "clip", "settings": [{"key": "CUDANoStablePerfLimit", "value": true}]}]}')
        env["HOME"] = str(work / "home")
    return subprocess.Popen(command, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)


def run(load, way, rounds, hz, seconds, work):
    beside, recorder = [], None
    length = seconds + 4
    if way != "nothing":
        beside.append(subprocess.Popen([load, "0", str(FPS), str(length)], stdout=subprocess.DEVNULL))
        if way != "copy":
            recorder = encoder(way, work)
    time.sleep(2.0)
    smi = subprocess.Popen(["nvidia-smi", f"--query-gpu={QUERY}", "--format=csv,noheader,nounits", "-lms", "250"],
                           stdout=subprocess.PIPE, text=True)
    said = subprocess.run([load, str(rounds), str(hz), str(seconds)], stdout=subprocess.PIPE, text=True,
                          check=True).stdout.strip()
    smi.terminate()
    rows = [[float(v) for v in line.split(",")] for line in smi.communicate()[0].splitlines()
            if line.count(",") == 5 and "N/A" not in line]
    more = ""
    if recorder:
        stat = pathlib.Path(f"/proc/{recorder.pid}")
        if recorder.poll() is None:
            ticks = (stat / "stat").read_text().rsplit(")", 1)[1].split()
            cpu = (int(ticks[11]) + int(ticks[12])) / os.sysconf("SC_CLK_TCK")
            rss = next(l for l in (stat / "status").read_text().splitlines() if l.startswith("RssAnon"))
            more = f" cpu {cpu:.1f}s {' '.join(rss.split())}"
        recorder.terminate()
        out, err = recorder.communicate()
        speeds = [l.split("=")[1] for l in out.splitlines() if l.startswith("fps=")]
        more += f" encoded {speeds[-1] if speeds else 'nothing'} fps {err.strip()[:200]}"
        # The rate is an average from ffmpeg's start, so a little under 60.
        if not speeds or float(speeds[-1]) < 0.95 * FPS:
            more += " NOT VALID: the encoder did not keep up"
    for one in beside:
        one.terminate()
        one.wait()
    mid = [statistics.median(c) for c in zip(*rows[len(rows) // 4:])] if rows else [0] * 6
    gpu, enc, core, mem, watts, vram = mid
    print(f"{way:19} {said}\n{'':19} gpu {gpu:.0f}% encoder {enc:.0f}% core {core:.0f} memory {mem:.0f} MHz "
          f"{watts:.0f} W, {vram:.0f} MiB{more}", flush=True)


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("work", type=pathlib.Path)
    ask.add_argument("--load", action="append")
    ask.add_argument("--seconds", type=float, default=5)
    ask.add_argument("ways", nargs="*", metavar="WAY", help=" ".join(WAYS))
    args = ask.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    load = os.environ.get("CLIP_LOAD", str(pathlib.Path(__file__).parent / "target/release/load"))
    pictures(args.work)
    for one in args.load or ["40:165", "40:0"]:
        rounds, hz = one.split(":")
        print(f"# a game of {rounds} rounds, {hz + ' Hz' if hz != '0' else 'as fast as it goes'}")
        for way in args.ways or WAYS:
            run(load, way, rounds, hz, args.seconds, args.work)
        run(load, "nothing", rounds, hz, args.seconds, args.work)


if __name__ == "__main__":
    main()
