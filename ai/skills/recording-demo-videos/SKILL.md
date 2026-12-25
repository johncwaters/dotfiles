---
name: recording-demo-videos
description: "Records a product demo video of a whole running app, the kind a website hero or launch post plays: storyboard, seeded state, replayed activity, 60 fps capture, and web encodes. Use for \"hero video\", \"demo video\", \"re-record the site video\", or a recording of the real app, not one component."
---

# Recording demo videos

A demo video sells one story on the real app. `capturing-ui` owns stills and the frame-exact clip of one component; this skill owns a realtime recording of the whole app, where live processes, sockets and timers rule out a frozen page clock. Worked example: `harness/site-capture` in the glimmervoid repo.

For each deliverable, read the project files it touches in one call, write it, then check it; check again after a fix. The ffmpeg flags and timing below are measured, so use them without probing. Rehearse a script on one second of small synthetic frames: full-size AV1 takes minutes and proves no more; synthetic pictures need no viewing.

## Story

The arc (pain, hero action, result, one idea) comes from the Demos section of `writing-in-voice`'s launch-or-pitch template, and motion timing from `animating`. These are the recording-side rules.

1. **Storyboard before recording.** A table of who is on screen, the state each starts in, and each beat with its time. Get it approved first: re-recording live agents costs money and an hour.
2. **Every beat shows cause and effect.** A session waiting for input gets answered on screen and visibly continues. A beat that only parks and moves on reads as the app hanging.
3. **Start states differ.** Stagger start times, with negative offsets for work already under way, so the opening frame is varied.
4. **Seed rich state, then have it changed.** Load a finished-looking document, board or dataset first and prompt the agent to edit it. A cheap model building from blank looks boring.
5. **Cut beats that do nothing.** A shortcut with no target, or a click whose view is already open, is dead air; remove it rather than retime it.

## Driving the app

1. **Keyboard first.** Move with the shortcut the product teaches. Click only what has no key, and show the click with a cursor overlay that glides to the target and pulses.
2. **Press until focused, bounded.** Press the key, wait, check the focus marker for the target, repeat up to a cap, then fail loudly naming the target. A fixed count breaks when the order shifts.
3. **Focus traps swallow shortcuts.** An embedded terminal, editor or input that holds focus eats app keys. Move focus to neutral app chrome before the shortcut, and report the trap as a product issue.
4. **Verify connections the story relies on.** A chip, badge or link that only renders once two things are joined needs that join in the recording script, checked in a frame.

## Live activity

1. **Record once, replay deterministically.** Run the real agents or backend once on throwaway tasks with the cheapest model that does the job, keep their output and timing, and replay it into an isolated instance for every capture. Retakes then cost nothing and match.
2. **Gate replay on the operator's answer.** Record each answer as input; on replay, pause that timeline at the answer until the key arrives from the capture script, then shift the rest by the wait.
3. **Pull latest before a billed re-record.** Recording on a stale branch means paying twice.

## Capture

1. **Check memory first.** `free -m`, and wait or free space below a few GB available. Short of memory, Chrome dies with `Target crashed` and agents stall, which reads as a script bug.
2. **60 fps from CDP screencast at 1x.** Playwright `recordVideo` is fixed at 25 fps. `Page.startScreencast` with `format: 'png', everyNthFrame: 1` and an ack per frame gives timestamped frames; at device scale 2 it fell to about 12 fps, so pick frames over pixels.
3. **Assemble by timestamp.** In an ffconcat file, each frame's `duration` runs to the following timestamp, the last one's to the end of the take. Put `option framerate 6000` under every `file` line. Without it ffmpeg clocks each PNG at 25 fps and a 60 fps take loses over half its frames. End the list with the last `file` line again, or the closing frame vanishes. `fps=60` then makes the rate constant; numbering frames instead drifts.
4. **Read the frames at every beat** and check the run log lists each one; exit 0 only proves the script finished.

## Encode and ship

```
awk '1; /^file /{print fine="option framerate 6000"; last=$0} END{print last; print fine}' window.ffconcat > fine.ffconcat
ffmpeg -reinit_filter 0 -f concat -safe 0 -i fine.ffconcat -vf fps=60,format=yuv420p -an -c:v libaom-av1 -crf 22 -b:v 0 -cpu-used 3 -row-mt 0 -g 600 demo.webm
ffmpeg -reinit_filter 0 -f concat -safe 0 -i fine.ffconcat -vf fps=60,format=yuv420p -an -c:v libx264 -preset veryslow -tune animation -crf 17 -profile:v high -level:v 4.2 -g 600 -movflags +faststart demo.mp4
ffmpeg -xerror -loglevel error -i demo.webm -f null -
```

Skip `awk` when the list has the option, which needs `-safe 0`. Keep `fine.ffconcat` in the list's folder: its paths are relative.

1. Ship AV1 webm first and H.264 mp4 as the fallback `<source>`, with `preload="metadata"` and a poster. A 1440x900 demo landed near 1 MB AV1 and 1.6 MB H.264 per 30 s.
2. `-row-mt 0`: row multithreading once wrote an AV1 stream that failed to decode. `-reinit_filter 0`, for GIFs too: a stray RGBA frame otherwise rebuilds the filter graph mid-stream, which once made a 24 MB GIF.
3. Decode-check every output. Any printed line means a damaged file, even at exit 0; a truncated encode still plays its first seconds.
4. A README GIF needs `palettegen=stats_mode=diff` and a low frame rate, and still runs several MB; link the video if size matters.
5. **Confirm the deploy, not the push.** `curl -sI <url>` and compare `content-length` with the local file. Same-URL assets stay cached in the viewer's browser, so tell the carbon unit to hard-refresh, or give the files a content hash in their names.
