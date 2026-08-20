# riddle — the diary of Tom Riddle, for reMarkable 2 and Paper Pro

Write on the page with your pen. After a pause, the diary **drinks your ink** —
your words fade into the paper — the page thinks for a moment, and an answer
writes itself back in a flowing hand, stroke by stroke, then fades away.

No screen glow, no keyboard, no chat UI. Just ink appearing on paper.

_This is the diary from [the demo](https://x.com/MaximeRivest)._

### 🪄 New to this? Start here

The released bundle targets a **reMarkable Paper Pro** in developer mode with a
launcher installed. If that sounds like a lot, it isn't —
**[remagic](https://github.com/maximerivest/remagic)** walks you through turning
on developer mode and sets up everything with one command. Come back here, drop
riddle in, and start writing to Tom.

Source builds also support the **reMarkable 2** through Quill's ARMv7 takeover
backend. That support is currently in the local Quill work described under
[Building](#building), not in Riddle's published bundle. The windowed qtfb
backend remains Paper Pro-only.

Already have xovi + AppLoad? Install from the [remagic](https://github.com/maximerivest/remagic)
catalog, [grab the prebuilt bundle](#install-the-prebuilt-bundle), or
[build from source](#building).

### Install with remagic (Paper Pro, easiest)

```sh
remagic install riddle     # checksum-verified download → AppLoad
remagic config riddle      # settings form in your browser (+ QR for phone)
```

Then in **AppLoad**: tap **Reload**, then **The Diary**. Write, and rest your
pen. (Or install it from the **Store** app right on the tablet.)

### Install the prebuilt bundle (Paper Pro)

1. Grab `riddle-<version>.zip` from the [latest release](https://github.com/MaximeRivest/riddle/releases/latest)
   and unzip it into a folder: `unzip riddle-*.zip -d riddle`
2. Copy the folder to your tablet:
   `scp -O -r riddle root@10.11.99.1:/home/root/xovi/exthome/appload/`
3. Add an API key: `cp oracle.env.example oracle.env` in that folder and put your `RIDDLE_OPENAI_KEY` in it (any OpenAI-compatible key). Or skip it to use [pi](#option-b--pi-the-power-path).
4. In **AppLoad**: tap **Reload**, then **The Diary**. Write, and rest your pen.

> ⚠️ **This modifies your device.** The prebuilt bundle and the catalog build
> run in **takeover mode**: tapping The Diary stops the whole reMarkable UI
> and takes the screen. Leave with a **5-finger tap** — the panel supervisor
> restores xochitl. It runs as root and drives the e-ink engine directly. It is
> released and tested for the **reMarkable Paper Pro** (ferrari, AArch64,
> OS 3.26–3.27). The source-built RM2 path uses a Quill backend verified on a
> reMarkable 2 running OS 3.27.3.0, but the complete Riddle app has not yet had
> the same on-device verification. Other models and OS versions may not work,
> and you use it entirely at your own risk. Not affiliated with reMarkable AS.
> Keep SSH access working before you install anything, and read
> [Takeover lifecycle and recovery](#takeover-lifecycle-and-recovery) before
> testing a source build.

## How it works

```
 pen (raw evdev, full 4096-level pressure, hardware event rate)
   │ strokes
   ▼
 riddle ── idle 2.8s → commit page → PNG ──► oracle (resident LLM process,
   │                                          streams reply sentence-by-sentence)
   ▼ strokes (Dancing Script → skeletonized to single-pixel pen paths)
 display backend
   ├── qtfb        — Paper Pro windowed mode, inside xochitl
   └── quill       — RM2/Paper Pro full takeover: xochitl stopped, vendor engine
                     driven directly for instant ink (lowest latency there
                     is; what the prebuilt bundle runs)
```

- **This repository** — the app (Rust). Pen input, ink surface, handwriting
  synthesis (rasterize → Zhang-Suen thinning → stroke tracing → animated
  replay), the oracle process manager, and both display backends.
- **[Quill](https://github.com/MaximeRivest/quill)** — the sibling takeover
  display host (C/C++). A
  clean-room, MIT-licensed adapter over the vendor `libqsgepaper.so` waveform
  engine, exposed as a small C ABI (`quill_init` / `quill_get_surface` /
  `quill_swap`) that riddle links against with `--features takeover`. The RM2
  work is only in the local sibling checkout for now; keep that checkout next
  to Riddle or set `QUILL_DIR`. Quill also carries a small family of demos
  (`scribble`, a pen-to-glass latency test, plus map, image, and GIF renderers).

## Gestures

| Do this | And |
|---------|-----|
| Write, then rest the pen | The diary drinks your ink and Tom replies |
| Write *"show me what I wrote about…"* | The remembered page **rises through the paper**: the date, your own handwriting rewriting itself stroke by stroke, Tom's old reply — all in faded ink. Touch the pen anywhere and today's page returns |
| Write *"what do you remember?"* | Tom answers with a handwritten list of remembered moments |
| Flip the marker | Erase |
| Draw a large **?** | Summon the built-in guide |
| Tap five fingers at once | Leave the diary *(takeover mode)* |
| Power button | The page turns to *"The diary sleeps."*, then the tablet suspends; press again to wake exactly where you were *(takeover mode)* |

In the windowed (qtfb) flavour, xochitl keeps the touchscreen and the power
button: close the diary from AppLoad instead.

## The diary remembers

Every finished page is kept — your actual pen strokes, a transcription, and
Tom's reply — so the diary can do three things:

- **Follow the conversation.** Recent pages ride along with each request, so
  Tom remembers what you wrote yesterday (both backends, same behavior).
- **Conjure the past.** Ask in ink — *"show me the page about the garden"*,
  *"find what I wrote on Tuesday"* — and the diary rewrites that page in
  front of you, in your own hand, dated, in faded ink. No buttons, no lists,
  no chrome: the pen is the only interface.
- **Answer from memory.** *"What do you remember?"* gets a handwritten index.

Memories live only on the tablet, in plain files under
`/home/root/riddle-data/memories` (delete the folder and the diary forgets;
the last ~400 pages are kept). `RIDDLE_MEMORY=off` in `oracle.env` turns all
of it off — no storage, and nothing extra sent with requests. Set
`RIDDLE_TZ_OFFSET` (hours from UTC) so memory dates read right.

## The oracle (the "spirit" in the diary)

The diary's replies come from a vision LLM that reads your handwriting from the
committed page (sent as an inline PNG). There are **two backends**, chosen at
startup — pick whichever you have:

### Option A — any OpenAI-compatible API (easiest, zero setup)

Set an API key and riddle talks straight to an OpenAI-compatible
`/chat/completions` endpoint. Works with OpenAI, OpenRouter, Groq, a local
server — anything that speaks the format. No extra software on the tablet.

```sh
export RIDDLE_OPENAI_KEY="sk-..."                       # required
export RIDDLE_OPENAI_BASE="https://api.openai.com/v1"   # optional (default)
export RIDDLE_OPENAI_MODEL="gpt-4o-mini"                # optional; must see images
export RIDDLE_OPENAI_REASONING="low"                    # thinking models only
export RIDDLE_OPENAI_MAX_TOKENS="2000"                  # runaway guard
```

Any vision-capable model works. On the tablet these live in `oracle.env`
next to the binary (see `oracle.env.example`, or just run
`remagic config riddle` — it has one-tap presets for OpenAI, OpenRouter,
and Gemini). Example with OpenRouter:

```sh
export RIDDLE_OPENAI_KEY="$OPENROUTER_API_KEY"
export RIDDLE_OPENAI_BASE="https://openrouter.ai/api/v1"
export RIDDLE_OPENAI_MODEL="openai/gpt-4o-mini"
```

Two gotchas with thinking models (Gemini 3.x, o-series): set
`RIDDLE_OPENAI_REASONING=low` for faster first ink (some providers reject
the field on non-thinking models — leave it unset there), and keep
`RIDDLE_OPENAI_MAX_TOKENS` roomy — hidden reasoning tokens count against it,
and a tight cap starves the visible reply.

Verify your setup before launching the diary:

```sh
riddle --oracle-test path/to/handwriting.png   # prints the streamed reply
```

Measured ~0.9–1.1 s to first ink on a Paper Pro. The HTTPS is built into riddle
(pure-Rust, no extra libraries).

### Option B — pi (the power path)

If you already run [`pi`](https://github.com/badlogic/pi-mono), riddle will use
a resident `pi --mode rpc` process kept warm (Node + your subscription auth
loaded once), so each turn pays only model latency. Used automatically when
`RIDDLE_OPENAI_KEY` is **not** set. Defaults (override in `oracle.env`):
pi at `/home/root/node/bin` (`RIDDLE_PI_BIN_DIR`), provider `openai-codex`
(`RIDDLE_PI_PROVIDER`), model `gpt-5.4-mini` (`RIDDLE_PI_MODEL`).

Both stream the reply sentence-by-sentence, so the quill starts writing seconds
before the model finishes. The persona prompt lives in `src/oracle.rs`.

A note on Tom's memory: with the HTTP backend every page is a fresh
conversation — Tom does not remember your previous page. With pi, the warm
session remembers everything since the diary was opened (and pi persists
that session in its own data dir on the tablet).

If the oracle can't answer — missing key, refused key, no Wi-Fi — Tom writes
the reason on the page instead of a reply, and the full error goes to the
journal (`journalctl -u riddle-takeover`).

## Building

Takeover builds are cross-compiled on Linux with the official SDK matching the
tablet. Riddle and the RM2-capable local Quill checkout must be siblings by
default:

```text
3rd/
├── quill/
└── riddle/
```

Set `QUILL_DIR=/absolute/path/to/quill` if they are elsewhere. The two takeover
targets are different executable architectures and their bundles are not
interchangeable:

| Build target | Tablet | Rust target | Default SDK |
|---|---|---|---|
| `ferrari` | reMarkable Paper Pro | `aarch64-unknown-linux-gnu` | `~/rm-sdk-3.26` |
| `rm2` | reMarkable 2 | `armv7-unknown-linux-gnueabihf` | `~/rm-sdk-3.27-rm2` |

### Windowed (AppLoad/qtfb) — Paper Pro only

The bundles above are the takeover flavour; the windowed flavour must be
built. Requires [xovi + AppLoad](https://github.com/asivery/rm-appload) on
the device.

```sh
git clone https://github.com/MaximeRivest/riddle
cd riddle
cargo build --release --target aarch64-unknown-linux-gnu
```

Install the binary to `/home/root/xovi/exthome/appload/riddle/` with an
`external.manifest.json` that sets `"qtfb": true` and points `"application"`
at the binary itself (the manifest in this repo is the takeover one — AppLoad
only hands riddle a window, via `QTFB_KEY`, when `qtfb` is true).

### Takeover (instant ink) — the one from the demo

Install the Rust targets once, then select the tablet explicitly. Each command
rebuilds the local Quill checkout for the same architecture before linking
Riddle, preventing an ARMv7 `libquill.so` from being reused in an AArch64 build
or vice versa.

```sh
rustup target add aarch64-unknown-linux-gnu armv7-unknown-linux-gnueabihf

# reMarkable Paper Pro
./build-takeover.sh ferrari
./scripts/make-bundle.sh ferrari    # dist/ferrari/riddle/

# reMarkable 2
./build-takeover.sh rm2
./scripts/make-bundle.sh rm2        # dist/rm2/riddle/
```

Override the SDK location with `RIDDLE_SDK=/opt/path/to/sdk`; it is forwarded to
Quill as `QUILL_SDK`. Current official SDKs provide their target's
`libqsgepaper.so` for linking. Older SDKs need a private matching copy under
`quill/vendor/`; that proprietary library must never be committed or bundled.
At runtime it comes from the tablet's `/usr/lib/plugins/scenegraph` directory.

The staged target directory contains Riddle, the matching `libquill.so` and
native `panel-supervisor`, Quill's takeover/recovery entrypoints, the Riddle
launch scripts, and the manifest. Copy that directory to
`/home/root/xovi/exthome/appload/riddle/`, or publish it to the catalog with
the target-specific path printed by `make-bundle.sh`.

### Takeover lifecycle and recovery

For a standalone AppLoad launch, `appload-launch.sh` detaches into the transient
`riddle-takeover` systemd unit. That unit runs Quill's native
`panel-supervisor`, which atomically records xochitl's original state, any
wakelock obligation, and Riddle's process group before launching the app. It
clears both known vendor lock files, supervises the whole app group, and restores
only the state it recorded. A normal exit, a 5-finger tap, SIGTERM, or an app
crash therefore goes through the same restoration path. Stop a running session
with:

```sh
ssh root@10.11.99.1 'systemctl stop riddle-takeover'
```

The power-button suspend path temporarily releases only the supervisor's named
wakelock, then re-acquires it before restoring the page. The supervisor also
re-acquires that lock before cleanup or explicit recovery, including after an
uncatchable app failure.

There is deliberately no outer `ExecStopPost` that blindly starts xochitl. If
the supervisor itself is killed uncatchably or restoration cannot be proven, it
keeps `/tmp/quill-panel-session.lock`, and later launches refuse to touch the
display. Once the transient unit and recorded app group are no longer running,
request the supervisor's validated recovery from the installed bundle:

```sh
ssh root@10.11.99.1 \
  '/home/root/xovi/exthome/appload/riddle/panel-recover.sh'
```

Recovery is a no-op when no record exists. It refuses corrupt or ambiguous
state and refuses while the recorded app group is alive; it restarts xochitl
only when the record says this session originally stopped it. Do not delete the
record or start xochitl behind a live supervisor.

When `REMAGIC_SESSION` is set, Remagic Home already owns the panel lifecycle.
Riddle runs directly in that session instead of creating a systemd unit or a
second Quill supervisor, so the host remains responsible for restoration.

The AppLoad/remagic install flow above is only verified on Paper Pro. On RM2,
keep SSH access available and treat the source-built takeover bundle as an
early hardware port until Riddle's pen corners, exit gesture, suspend/resume,
and cleanup flow have been exercised on glass.

## What leaves the device

- Each committed page is rasterized to a small grayscale PNG and sent to the
  oracle **you** configured — nothing else ever leaves the tablet, and there
  is no telemetry.
- The PNG (`/tmp/riddle-page.png`) is deleted as soon as the oracle has read
  it; set `RIDDLE_KEEP_PAGE=1` to keep the last page around for debugging.
- riddle never writes replies to disk. The pi backend, however, keeps its own
  session history in its data dir — the HTTP backend keeps nothing.
- Tom stays in character by design: the persona prompt (see
  `src/oracle.rs`) tells the model it is the diary and nothing else.

## Fonts

The reply hand is [Dancing Script](https://github.com/googlefonts/DancingScript)
(SIL OFL 1.1 — see `fonts/OFL.txt`).

## License

MIT for everything in this repository (see `LICENSE`). The vendor libraries it
interposes (`libqsgepaper.so`, Qt) are **not** included and must come from
your own device/SDK.
