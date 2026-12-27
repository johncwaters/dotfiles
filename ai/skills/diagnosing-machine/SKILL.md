---
name: diagnosing-machine
description: "Diagnoses Linux machine slowdowns and internet lag: checks live CPU, RAM, zram swap thrashing, swappiness, GPU thermals, per-socket bandwidth, and router-to-WAN latency. Use for \"pc is slow\", \"high ping\", \"internet lag\", \"stuttering\", or a performance check."
---

# Diagnosing machine

Read-only Linux diagnostics for local performance and network latency so agents can pinpoint CPU, swap, GPU, or bandwidth culprits in one pass.

Run both checks in parallel:

- `node ~/.claude/skills/diagnosing-machine/system.ts`
- `node ~/.claude/skills/diagnosing-machine/network.ts [--mtr]`

Pass `--mtr` to `network.ts` when router ping is flat while public ping spikes, to isolate which hop adds latency or packet loss.

## Sandbox and platform notes

Sandboxed shells isolate PID and network namespaces without failing commands, so both scripts emit a `NOTE sandboxed:` line when `/proc` shows fewer than 10 PIDs or `/proc/net/dev` shows only `lo`. When that line appears, rerun the script outside the sandbox to inspect host processes and interfaces. On non-Linux hosts (macOS), both scripts print `skipped: linux only` and exit 0.

## Interpreting results

- **Swap thrashing (`zram0` + `vm.swappiness`)**: high `si`/`so` in `vmstat` alongside gigabytes in `zram0` `ram_used` and a swapped active app means physical RAM is squeezed by compressed swap; check `vm.swappiness` (Pop!_OS defaults to `180`).
- **Local vs upstream lag**: compare `router` ping against `public` (`1.1.1.1`) ping and `dRX`/`dTX` on `TOP EXTERNAL TCP SOCKETS`. Flat router ping with spiking public ping while this machine sends and receives little WAN traffic points to another LAN device saturating the WAN queue or ISP congestion; rerun `network.ts --mtr` to confirm whether spikes begin at Hop 2.

## Scripts

- `system.ts`: reports uptime, memory, `zram0` overhead, `vm.swappiness`, live `vmstat`, GPU clocks/thermals, live top CPU processes, and top RSS+swap consumers.
- `network.ts`: measures live interface RX/TX Mbps and drops, router and `1.1.1.1` ping latency/jitter, top external TCP sockets by live delta bytes, and optional `mtr` hops (`--mtr`).
