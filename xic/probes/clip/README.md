# Saving the last 30 seconds of a game: what it would cost

An investigation, no feature code. Measured on the laptop (RTX 4070 Laptop,
driver 620.85.02, Ryzen 7 7840HS, 15 GB) with stand-ins for a game: no real
game, nothing on the real display. "Not measured" at the end says what that
leaves open.

## Recommendation

Build it ourselves, as a process of its own (`xic clip`, started by xic as
`xic portal` is), with Vulkan Video through ash and **H.264 at 40 Mbit/s,
60 pictures a second**. It runs only while a game is fullscreen and the
feature is on.

- **Today's numbers favour NVENC**, which an outside program can use: it cost
  less than Vulkan Video at all three loads. By how much is not settled, the
  runs being few and uneven. Ours is chosen for other reasons: no dependency, no
  question at each start, and the game's surface alone.
- A game at 165 Hz with 4.8 ms of GPU work a frame takes about 0.1 to 0.2 ms
  longer per frame. In the middle run about 4 to 8 % of its frames were late with
  Vulkan, 0 to 1 % with NVENC and 0.4 % alone. A game that already fills the GPU
  loses 4 to 5 % of its frame rate with Vulkan, 1.5 to 2 % with NVENC.
- **With under about 1 ms to spare each refresh, any way of recording is felt**,
  xic's plain copy of the picture alone about as much as NVENC, Vulkan more.
- ffmpeg's separate conversion before its Vulkan encoders, which ours would not
  have, is a likely reason for the gap, but that is untested. So the first thing
  to build is that one step, measured against NVENC. If Vulkan stays behind, this
  recommendation has to be looked at again.
- It ends nothing about direct scanout: xic's captures already copy the game's
  buffer aside while the display goes on reading it.
- 30 seconds are 150 MB of memory.
- An outside program would be a dependency the user installs, asks which screen
  to share at every start, and records the whole monitor, notifications included.

If the feature is wanted sooner, gpu-screen-recorder through our portal is the
stopgap. Before anything is built, two choices are the user's: whether it is
off until switched on (I would), and whether clips have the game's sound only.

## Since built

`xic clip` (`src/backend/clip/`, `src/render/vulkan/video/`) is the encoder
this asked for. Measured as it was made, before it moved into xic:

- Quality at 20 / 40 / 60 Mbit/s asked: ours 34.4 / 37.6 / 38.9 dB, ffmpeg's
  h264_vulkan 34.6 / 37.9 / 39.2, NVENC 34.8 / 38.1 / 39.5.
- Beside a real match of Overwatch at 158 pictures a second, 60 Mbit/s: 157.6
  and 157.9 with it, 158.0 and 158.0 without. Late pictures 11 and 12 against 7
  and 4 a stretch; why is not known.
- The step from colours to the encoder's took 0.09 ms, a whole picture 2.85 ms.
- Clips are 60 Mbit/s, not 40: they are the originals smaller copies are made
  from. 30 seconds are then up to 310 MB of memory.

## The three ways

| | Ours, Vulkan Video | gpu-screen-recorder / OBS | Nothing |
|---|---|---|---|
| Game that fills the GPU | -4 to -5 % fps | -1.5 to -2 % with NVENC, -4 to -5 % with its Vulkan encoders | 0 |
| Game at 165 Hz, 4.8 ms a frame (middle run) | +0.1 to 0.2 ms, 4 to 8 % late | NVENC: +0.1 ms, 0 to 1 % late | 0.4 % late |
| Game at 165 Hz, 5.6 ms a frame | 60 to 93 % late, fell behind in 4 of 6 runs | NVENC: 34 to 64 % late, fell behind in 1 of 5 | 11 to 36 % late, in 0 of 13 |
| Power at 165 Hz | +3 to 5 W | +3 to 5 W | 0 |
| Memory for 30 s | 150 MB and a small process | 150 MB and the program | 0 |
| Pictures | the game's surface alone | the whole monitor, through our portal | |
| Start | by itself | the portal's question each time | |
| Windows kept from shares | black, as in any capture | black through the portal; not with its own monitor capture | |
| New dependency | none | the program, and ffmpeg with it | none |

The outside column's costs are ffmpeg's NVENC and Vulkan encoders, which those
programs use too; neither program is installed, so neither was run.

## Numbers

`cost.py`: `load` draws 2560x1600 on the graphics queue as a game would. Beside
it run the plain copy xic makes for a capture, 60 times a second, and ffmpeg
turning pictures that stay on the GPU into NV12 and encoding them at 40 Mbit/s.

A game as fast as it goes (4.3 ms a frame; one run of 4 s each, two of nothing):

| | fps | change | encoder busy |
|---|---|---|---|
| nothing | 225.8, 230.8 | | |
| the copy alone | 228.0 | none seen | |
| H.264, Vulkan | 216.5 | -5 % | 15 % |
| HEVC, Vulkan | 219.0 | -4 % | 11 % |
| AV1, Vulkan | 218.8 | -4 % | 10 % |
| H.264, NVENC | 223.8 | -2 % | 20 % |
| HEVC, NVENC | 224.8 | -1.5 % | 28 % |
| AV1, NVENC | 224.5 | -1.7 % | 17 % |

The two runs of nothing differ by 2 %, so NVENC's cost is about the noise. The
likely reason Vulkan costs more is ffmpeg's separate conversion to NV12 (a
libplacebo pass); one small shader from the game's buffer straight to NV12
would do both jobs, but that is untested.

A game held to 165 Hz, 4.8 ms of its 6.06 ms used (six rounds of 4 s, others
building on the machine meanwhile):

| | median frame | p99 of each run | late (over 6.06 ms), lowest to highest | middle run |
|---|---|---|---|---|
| nothing (12 runs) | 4.92 to 5.10 ms | 5.0 to 24.2 ms | 0 to 14.9 % | 0.4 % |
| H.264, Vulkan (6) | 5.00 to 5.22 | 5.6 to 15.5 | 0.2 to 8.9 % | 3.9 % |
| HEVC, Vulkan (5) | 5.06 to 7.38 | 5.6 to 53.9 | 0 to 64.4 % | 8.2 % |
| H.264, NVENC (6) | 5.01 to 5.13 | 5.5 to 13.8 | 0 to 11.4 % | 1.3 % |
| HEVC, NVENC (6) | 4.99 to 6.10 | 5.3 to 23.0 | 0 to 51.2 % | 0.1 % |

The spread is wide and nothing alone has bad runs too, so the middle run says
more than the ends. One HEVC run over Vulkan is left out: its encoder made only
7 pictures a second. `cost.py` now marks such a run.

Near the limit, 5.6 ms of the 6.06 (`--load 52:165`, runs of 5 s). The first
column is one run each and three of nothing; the second a repeat by someone else
with the CPU at most 25 % busy, two runs each and ten of nothing:

| | late, median frame | repeat: late | repeat: median frame |
|---|---|---|---|
| nothing | 18 to 29 %, 5.8 to 5.9 ms | 11 to 36 %, middle 23 % | 5.8 ms |
| the copy alone | 57 %, 6.1 ms | 53, 65 % | 6.5, 39.8 ms |
| H.264, NVENC | not run | 64, 34 % | 21.5, 6.0 ms |
| HEVC, NVENC | 39 %, 5.9 ms | 40, 59 % | 6.0, 6.6 ms |
| H.264, Vulkan | 89 %, 49 ms | 84, 60 % | 32.8, 6.1 ms |
| HEVC, Vulkan | 93 %, 46 ms | 80, 64 % | 33.4, 6.2 ms |

Every way hurts here. The game fell behind (a median far over 6 ms) in 4 of 6
runs with Vulkan, 1 of 5 with NVENC, 1 of 3 with the copy alone and none of 13
with nothing. The copy costs about as much as NVENC; Vulkan costs more, though
this few runs do not settle by how much. Three more rounds on a busy machine are
left out: nothing alone was 22 to 100 % late in them.

The repeat at 4.8 ms points the same way: late were 10.4, 8.4 and 0.1 % with
Vulkan, 5.9, 0.1 and 0 % with NVENC, and with nothing 12 and 7.2 % in two of
seven runs and about 0 in the others.

**A game with under about 1 ms to spare each refresh will feel
recording.** The stand-in never skips a frame, so once late it stays
late for a while; a real game would drop one.

NVIDIA's driver is known to lower the memory clock for programs that use CUDA,
as NVENC does (gpu-screen-recorder ships a profile against it). Not seen here:
8001 MHz throughout, with and without the profile.

`nested.py`: vkcube and gamescope fullscreen in nested xic, captured by
`xic-bench --capture` at every picture (60 a second, through shared memory, so
with a read back a recorder would not need). Shown frames stayed at 60.0 fps
with no missed refresh in the last run. From commit to picture, gamescope's p99
was 2.6 ms alone, 4.7 captured and 12.3 alone again (median 2.1, 2.1 and 9.9):
that figure moves by itself, and shows no cost of capturing either way. An earlier run had stalls of 100 to 183 ms, in the
stretches *without* a capture.

`quality.sh`, PSNR of the average picture against what the encoder was given
(a moving fractal with noise, hard to encode):

| | about 25 Mbit/s | about 50 | about 75 |
|---|---|---|---|
| H.264, Vulkan / NVENC | 34.9 / 35.1 dB | 38.0 / 38.3 | 39.5 / 39.6 |
| HEVC, Vulkan / NVENC | 36.5 / 36.5 | 39.0 / 39.1 | 40.0 / 40.0 |
| AV1, NVENC | 36.0 | 39.1 | 40.3 |
| AV1, Vulkan | broken | broken | broken |

## Which codec

- **H.264**: plays wherever a clip is sent. A decibel or so behind HEVC at the
  same size. The one to start with.
- **HEVC**: better per bit and a quarter less work for the encoder, but browsers
  and chat programs are unsure to play it. A setting later; most of the code is
  shared.
- **AV1**: not through Vulkan now. ffmpeg's av1_vulkan wrote streams at
  2560x1600 that no decoder here could read (1080p was fine at a constant rate);
  whether ffmpeg or the driver is at fault was not looked into. ash 0.38 also
  has no types for it.

`caps`: asked through ash, the driver takes H.264 up to 4096x4096 and HEVC up to
8192x8192, both with constant and variable rate.

## How ours would work

1. **Pictures.** The game's buffer is read as a texture, 60 times a second,
   into a buffer of the recorder's. This is xic's existing capture path
   (`event_loop/capture.rs`): `backend/drm/output/recovery.rs` lets a client's
   buffer go on being scanned out while a capture is drawn, and the game gets
   its buffer back only after the copy has read it. Only a picture that has to
   be composed waits for a capture. New: capture of one window's surfaces
   instead of a monitor's picture, so no notification or menu gets into a clip.
   A game kept from shares is not recorded at all.
2. **Encoding.** The recorder turns the picture into NV12 and encodes on the
   encoder's own queue. It is another process, so a slow driver call or a crash
   there never holds up xic, and its memory goes when it ends.
3. **Memory.** The encoded pictures lie in one ring, allocated at the start:

   | rate | 30 s |
   |---|---|
   | 20 Mbit/s | 75 MB |
   | 40 Mbit/s | 150 MB (a test clip: 153 MB) |
   | 60 Mbit/s | 225 MB |

   Kept raw, 30 s would be 11 GB as NV12, so it has to be encoded all the time.
   A keyframe every second lets a clip start within a second of the 30. On the
   GPU ffmpeg's H.264 took 219 MiB with one picture held (HEVC 153 MiB); a
   recorder with only the pictures it needs should be near that.
4. **Sound.** A PipeWire stream linked to the game's own output, not to the
   speakers. `sound.sh` shows it: of two programs playing, the recording has
   the first at -24 dB and the other at -90 dB, which is silence. 30 s of raw
   sound are 5.8 MB, so the ring needs no codec. Our `pipewire/` crate speaks
   the protocol but only sends video: receiving audio and linking are new. The
   game's stream has to be found by its process, and Proton's goes through
   PipeWire's PulseAudio service; that part is untried.
5. **Saving.** The key makes the recorder write the ring into an MP4 on a thread
   of its own. Our own code can write the file. Open: the sound's codec. Raw or
   FLAC sound in MP4 is little code but may not play everywhere; AAC is a large
   piece of code, or is left to ffmpeg where it is installed.

The libc and ash rule allows all of it: Vulkan Video is in ash (H.264 and HEVC),
the rest is protocol and file format we write. NVENC directly would need NVIDIA's
own library loaded as well, so it takes a decision against the rule. It would be
worth asking for if our Vulkan way stays as far behind it as ffmpeg's is here.

## The outside programs

- **gpu-screen-recorder** keeps a replay in memory and saves it on SIGUSR1 or by
  its `gsr-cli`, so xic would only start it and tell it. With `-w portal` it gets
  xic's pictures, with hidden windows black. Our portal keeps no permission
  (`persist_mode` 0), so the question comes at each start; that could be changed
  for a program xic starts itself. Recording a monitor without the portal reads
  the display's planes with root rights and **goes past "kept from shares"**.
- **OBS** has a replay buffer too, but its whole window has to run, and the
  recorder's own documentation calls OBS the heavier of the two.

## Not measured

- **Direct scanout on the panel at 165 Hz with a capture running.** Nested, xic
  always composes. That it goes on is read from the code, not seen.
- xic's copy on its high priority queue: the driver refuses one to a program
  without the right, so the copies here ran at normal priority.
- Real games, their dips and their heat; runs were 4 to 8 seconds.
- gpu-screen-recorder and OBS themselves.
- The memory traffic of a game: the stand-in reads a texture of one colour, which
  the driver may keep compressed, so it and the copy may cost less than real
  ones, and NVENC's and Vulkan's effect on memory may be understated.
- An encoder of our own: only the driver's limits were asked through ash.
- Whether chat programs play the sound codecs above.

So the first step of building should be pictures only, one codec, and
compared with NVENC in `cost.py` and then
`scripts/measure-game.sh` in a real game with it on and off, before sound and
files. If that costs a real game more than here, stop there.

## Running the probes

From this folder; WORK is any folder with 1.5 GB free.

    cargo build --release                 # load and caps
    ./cost.py WORK                        # about 3 minutes
    ./cost.py WORK --load 44:165 nothing h264_vulkan
    ./quality.sh WORK                     # after cost.py
    ./sound.sh WORK/sound                 # silent, a PipeWire of its own
    target/release/caps

`nested.py` says itself how it is run.
