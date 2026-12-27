use crate::language::Language::{C, CSharp, Dart, GdScript, Go, Java, Kotlin, Python, Ruby, Rust, Shell, Swift, Tsx, TypeScript, WorkflowStep};
use crate::rule::{Passing, Rewrite};

pub const REWRITES: &[Rewrite] = &[
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "server.start();\nawait new Promise((resolve) => setTimeout(resolve, 500));\nawait fetch(server.url);",
        write: "server.start();\nawait once(server, 'listening');\nawait fetch(server.url);",
    },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "import { setTimeout as pause } from 'node:timers/promises';\nawait pause(500);",
        write: "import { once } from 'node:events';\nawait once(server, 'listening');",
    },
    Rewrite { languages: &[TypeScript, Tsx], refused: "const { setInterval: every } = require('timers');", write: "const { once } = require('events');" },
    Rewrite { languages: &[TypeScript, Tsx], refused: "const pause = require('node:timers/promises').setTimeout;", write: "const once = require('node:events').once;" },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "import * as clock from 'node:timers';\nclock.setTimeout(stop, 500);",
        write: "import { once } from 'node:events';\nonce(server, 'close').then(stop);",
    },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "import { scheduler } from 'node:timers/promises';\nawait scheduler.wait(500);",
        write: "import { once } from 'node:events';\nawait once(server, 'listening');",
    },
    Rewrite { languages: &[Python], refused: "worker.start()\ntime.sleep(2)\nread(worker)", write: "worker.start()\nworker.is_ready.wait(timeout=READY_TIMEOUT_SECONDS)\nread(worker)" },
    Rewrite { languages: &[TypeScript, Tsx], refused: "import { sleep as wait } from './clock';\nawait wait(5000);", write: "import { sleep } from './clock';\nawait sleep(reply.retryAfterMs);" },
    Rewrite { languages: &[Python], refused: "from asyncio import (\n    sleep as nap,\n)", write: "from asyncio import timeout" },
    Rewrite { languages: &[Python], refused: "import threading as threads\nthreads.Timer(5, stop)", write: "import threading as threads\nthreads.Thread(target=stop)" },
    Rewrite {
        languages: &[Rust],
        refused: "fn read(worker: Worker) {\n    worker.start();\n    thread::sleep(Duration::from_millis(50));\n    worker.read();\n}",
        write: "fn read(worker: Worker) -> Result<Reading, RecvTimeoutError> {\n    let readings = worker.start();\n    readings.recv_timeout(READING_DEADLINE)\n}",
    },
    Rewrite { languages: &[Rust], refused: "use tokio::time::{Duration, sleep as pause};", write: "use tokio::time::{Duration, timeout};" },
    Rewrite {
        languages: &[Go],
        refused: "package poll\n\nimport clock \"time\"\n\nfunc rest() {\n\tclock.Sleep(2 * clock.Second)\n}",
        write: "package poll\n\nfunc rest(worker Worker) {\n\t<-worker.Ready\n}",
    },
    Rewrite {
        languages: &[Go],
        refused: "package poll\n\nfunc read(worker Worker) {\n\tworker.Start()\n\ttime.Sleep(2 * time.Second)\n}",
        write: "package poll\n\nfunc read(worker Worker) {\n\tworker.Start()\n\t<-worker.Ready\n}",
    },
    Rewrite {
        languages: &[Go],
        refused: "package poll\n\nfunc read(worker Worker) {\n\ttimer := time.NewTimer(5 * time.Second)\n\t<-timer.C\n}",
        write: "package poll\n\nfunc read(worker Worker) {\n\t<-worker.Ready\n}",
    },
    Rewrite { languages: &[Java, C, CSharp], refused: "worker.start();\nThread.sleep(500);", write: "worker.start();\nworker.join(deadlineMs);" },
    Rewrite { languages: &[Swift], refused: "worker.start()\nThread.sleep(forTimeInterval: 0.5)", write: "for await reading in worker.readings {\n    show(reading)\n}" },
    Rewrite { languages: &[Kotlin], refused: "worker.start()\ndelay(500)", write: "worker.start()\nworker.join()" },
    Rewrite { languages: &[Dart], refused: "worker.start();\nawait Future.delayed(const Duration(milliseconds: 300));", write: "await worker.start();" },
    Rewrite { languages: &[GdScript], refused: "door.open()\nawait get_tree().create_timer(0.5).timeout", write: "door.open()\nawait door.animation_finished" },
    Rewrite { languages: &[Ruby], refused: "worker.start\nsleep 2", write: "worker.start\nworker.join(DEADLINE_SECONDS)" },
    Rewrite { languages: &[Shell], refused: "server &\nsleep 2\ncurl \"$url\"", write: "server &\ncurl --retry 5 --retry-connrefused --max-time 10 \"$url\"" },
    Rewrite { languages: &[Shell], refused: "sleep $((2 + 3))", write: "sleep \"$retry_after\"" },
    Rewrite { languages: &[WorkflowStep], refused: "docker compose up --detach\nsleep 10", write: "docker compose up --detach --wait" },
];

pub const PASSING: &[Passing] = &[
    Passing { languages: &[TypeScript, Tsx], code: "await sleep(reply.retryAfterMs);\nawait fetch(url, { signal: AbortSignal.timeout(5000) });" },
    Passing { languages: &[TypeScript, Tsx], code: "socket.setTimeout(5000);\nconst example = 'await sleep(500)';" },
    Passing { languages: &[TypeScript, Tsx], code: "import { setTimeout as sleep } from 'node:timers/promises';\nawait sleep(reply.retryAfterMs);" },
    Passing { languages: &[TypeScript, Tsx], code: "import timers, { clearTimeout as stop } from 'node:timers';\nconst moment = \"import { setTimeout as pause } from 'timers'\";" },
    Passing { languages: &[TypeScript, Tsx], code: "import { sleep as wait } from './clock';\nawait wait(backoffMs);" },
    Passing { languages: &[Go], code: "package poll\n\nimport clock \"time\"\n\nfunc opened() clock.Time {\n\treturn clock.Now()\n}" },
    Passing { languages: &[Python], code: "import threading as threads\nlock = threads.Lock()" },
    Passing { languages: &[Python], code: "await asyncio.sleep(retry_after)\nawait asyncio.sleep(0)" },
    Passing { languages: &[Rust], code: "async fn wait(retry_after: u64) {\n    sleep(Duration::from_secs(retry_after)).await;\n}" },
    Passing { languages: &[Go], code: "package poll\n\nfunc read(limit time.Duration) {\n\tselect {\n\tcase <-time.After(limit):\n\t}\n}" },
    Passing { languages: &[Go], code: "package poll\n\nfunc retry(backoff time.Duration) {\n\ttimer := time.NewTimer(backoff)\n\tdefer timer.Stop()\n\t<-timer.C\n}" },
    Passing {
        languages: &[Shell, WorkflowStep],
        code: "sleep \"$retry_after\"\nsleep $((attempt * 10))\nDELAY=1\nuntil ready; do\n  sleep \"$DELAY\"\n  DELAY=$((DELAY * 2))\ndone\ntimeout 5 curl \"$url\"\nsleep infinity",
    },
];
