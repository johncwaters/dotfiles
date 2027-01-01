import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { buildPlan, coverage } from "../lib/build-plan.ts";
import { validateGraph } from "../lib/graph.ts";
import type { DesignSpec, Unit } from "../lib/graph.ts";

const trial = Date.parse("2027-01-01T00:00Z");
function fixture(repoRoot = process.cwd()) {
  const spec = JSON.parse(fs.readFileSync(path.join(import.meta.dirname, "sliced-example.json"), "utf8")) as DesignSpec;
  spec.repoRoot = repoRoot;
  spec.nodes = spec.nodes.filter(node => node.kind !== "openQuestion");
  spec.edges = spec.edges.filter(edge => edge.kind !== "deferredBy");
  const units = spec.nodes.filter(node => node.kind === "unit");
  const goal = spec.nodes.find(node => node.kind === "goal");
  if (!goal) throw new Error("Fixture needs a goal");
  goal.inventory = ["CSV", "prices"];
  for (const unit of units) {
    unit.reads = [];
    unit.covers = unit.id === "U1" ? ["CSV"] : ["prices"];
    unit.checks = [{ run: "node --version" }];
  }
  const second = units[1];
  if (!second) throw new Error("Fixture needs a second unit");
  return { spec, units, goal, second };
}

test("the trial runs separate scopes together and respects dependencies, reads and expiry", () => {
  const { spec, second, goal } = fixture();
  const plan = () => buildPlan(spec, trial).strategy;
  assert.equal(plan().mode, "serial");
  spec.edges = spec.edges.filter(edge => edge.kind !== "dependsOn");
  second.changes = ["other"];
  const parallel = plan();
  if (parallel.mode !== "swarm") throw new Error("Expected a swarm");
  assert.deepEqual(parallel.waves, [["U1", "U2"]]);
  assert.equal(parallel.expires, "2027-01-14T00:00:00Z");
  assert.equal(buildPlan(spec, Date.parse("2027-01-14T00:00Z")).strategy.mode, "serial");
  second.reads = ["src/"];
  assert.equal(plan().mode, "serial");
  second.reads = [];
  goal.risk = "critical";
  assert.equal(plan().mode, "serial");
});

test("a shared inventory item needs every owner, and gaps cannot pass validation", () => {
  const { spec, goal, second } = fixture();
  second.covers = ["CSV"];
  const proof = new Map<Unit["id"], "verified">([["U1", "verified"]]);
  assert.equal(coverage(spec, proof).verified, 0);
  assert.ok(validateGraph(spec).some(error => error.includes("unassigned inventory ID prices")));
  proof.set("U2", "verified");
  assert.equal(coverage(spec, proof).verified, 1);
  for (const inventory of [[], ["CSV", "CSV"], [" "], [42], null]) {
    Object.assign(goal, { inventory });
    assert.ok(validateGraph(spec).some(error => error.includes("single-line IDs")));
  }
});

test("cut and verify require landed tickets, a ready checkout and checks that end", async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "build-plan-"));
  try {
    const { spec, units, second } = fixture(root);
    spec.status = "challenged";
    spec.challengeStamp = "CHALLENGE: 2 kept, 0 shrunk, 0 cut";
    spec.challengedUnitIds = ["U1", "U2"];
    spec.challengeLedger = { lanes: ["simplify"], steps: units.map((unit, index) => ({
      step: index + 1, unitIds: [unit.id], outcome: "kept",
      verdicts: [{ lane: "simplify", verdict: "KEEP", because: "required", evidence: "src/export/index.ts:14" }],
    })) };
    const run = (cmd: string, ...args: string[]) => spawnSync(cmd, args, { cwd: root, encoding: "utf8" });
    const git = (...args: string[]) => {
      const gitProcess = run("git", "-c", "user.name=t", "-c", "user.email=t@t", ...args);
      assert.equal(gitProcess.status, 0, gitProcess.stderr);
    };
    git("init", "-q");
    git("commit", "--allow-empty", "-m", "Old generation", "-m", "Ticket: export/U2");
    const file = path.join(root, "export.json");
    const cutScript = path.resolve(import.meta.dirname, "../cut.ts");
    const parallel: DesignSpec = {
      ...spec,
      edges: spec.edges.filter(edge => edge.kind !== "dependsOn"),
      nodes: spec.nodes.map(node => node.kind === "unit" ? { ...node, changes: [`test/${node.id}.test.ts`] } : node),
    };
    const wave = path.join(root, "wave.json");
    fs.writeFileSync(wave, JSON.stringify(parallel), "utf8");
    const duringTrial = "data:text/javascript," + encodeURIComponent(`Date.now = () => ${trial}`);
    const planned = run("node", "--import", duringTrial, cutScript, wave);
    assert.equal(planned.status, 0, planned.stderr || planned.stdout);
    const intent = JSON.parse(fs.readFileSync(path.join(root, "wave.intent.json"), "utf8")) as { build: ReturnType<typeof buildPlan> };
    const strategy = intent.build.strategy;
    if (strategy.mode !== "swarm") throw new Error("Missing worker handoff");
    assert.equal(strategy.handoff.launch, "await-spawn-reply");
    assert.match(strategy.handoff.workerBrief, /drive the program/);
    assert.match(strategy.handoff.workerBrief, /output and exit status/);
    const coverageScript = path.resolve(import.meta.dirname, "../coverage.ts");
    const verify = (...flags: string[]) => run("node", coverageScript, file, "--verify", ...flags);
    second.checks = [{ run: "node check.mjs" }];
    fs.writeFileSync(file, JSON.stringify(spec), "utf8");
    const cut = run("node", cutScript, file);
    assert.equal(cut.status, 0, cut.stderr || cut.stdout);
    git("commit", "--allow-empty", "-m", "CSV", "-m", "Ticket: export/U1");
    const pending = verify();
    assert.equal(pending.status, 1, pending.stderr);
    assert.equal((JSON.parse(pending.stdout) as { verified: number; tickets: Record<string, string> }).verified, 1);
    const old = run("git", "rev-parse", "HEAD~1").stdout.trim();
    git("commit", "--allow-empty", "-m", "Squashed prices");
    const squash = run("git", "rev-parse", "HEAD").stdout.trim();
    fs.writeFileSync(path.join(root, "check.mjs"), "", "utf8");
    assert.equal((JSON.parse(verify("--landed", `U2=${squash}`).stdout) as { verified: number }).verified, 2);
    assert.match(verify("--landed", `U2=${old}`).stderr, /names no commit made since the cut/);
    assert.match(verify("--landed", `U9=${squash}`).stderr, /names no ticket of export/);
    git("commit", "--allow-empty", "-m", "Prices", "-m", "Ticket: export/U2");
    fs.writeFileSync(path.join(root, "check.mjs"), "process.exit(1)", "utf8");
    assert.equal((JSON.parse(verify().stdout) as { verified: number; tickets: Record<string, string> }).tickets.U2, "failed");
    fs.writeFileSync(path.join(root, "check.mjs"), "import fs from 'node:fs'; fs.writeFileSync('changed','1')", "utf8");
    assert.equal((JSON.parse(verify().stdout) as { verified: number; tickets: Record<string, string> }).tickets.U1, "stale");
    fs.writeFileSync(path.join(root, "check.mjs"), "", "utf8");
    second.changes.push("test/extra.test.ts");
    fs.writeFileSync(file, JSON.stringify(spec), "utf8");
    const savedPath = path.join(root, "export.intent.json");
    const saved = JSON.parse(fs.readFileSync(savedPath, "utf8")) as { build: { strategy: unknown } };
    saved.build.strategy = { mode: "serial", reason: "expired" };
    fs.writeFileSync(savedPath, JSON.stringify(saved), "utf8");
    const passed = verify();
    assert.equal(passed.status, 0, passed.stderr);
    assert.equal((JSON.parse(passed.stdout) as { verified: number; tickets: Record<string, string> }).verified, 2);

    type Report = { tickets: Record<string, string>; checks: Record<string, string> };
    const setup = path.join(root, "script/setup");
    fs.mkdirSync(path.dirname(setup));
    fs.writeFileSync(path.join(root, ".gitignore"), "generated\n", "utf8");
    fs.writeFileSync(path.join(root, "check.mjs"), "import fs from 'node:fs'; fs.readFileSync('generated')", "utf8");
    assert.equal((JSON.parse(verify().stdout) as Report).checks["node check.mjs"], "exit 1");
    fs.writeFileSync(setup, "#!/bin/sh\ntouch generated\n", "utf8");
    fs.chmodSync(setup, 0o755);
    assert.equal(verify().status, 0);
    fs.writeFileSync(setup, "#!/bin/sh\nexit 3\n", "utf8");
    const unready = JSON.parse(verify().stdout) as Report;
    assert.deepEqual(unready.checks, { "script/setup": "exit 3" });
    assert.deepEqual(unready.tickets, { U1: "failed", U2: "blocked" });
    fs.chmodSync(setup, 0o644);
    assert.deepEqual((JSON.parse(verify().stdout) as Report).checks, { "script/setup": "exit 126" });
    fs.rmSync(setup);

    const pidFile = path.join(root, "generated");
    const signalFile = path.join(root, "signal");
    const temporary = path.join(root, "temporary");
    fs.mkdirSync(temporary);
    fs.writeFileSync(path.join(root, ".gitignore"), "generated\nsignal\ntemporary\n", "utf8");
    const hang = `import fs from 'node:fs'; import { spawn } from 'node:child_process';
      spawn('sleep', ['300'], { stdio: 'inherit' });
      const signal = fs.readFileSync(${JSON.stringify(signalFile)}, 'utf8');
      if (signal) process.kill(Number(fs.readFileSync(${JSON.stringify(pidFile)}, 'utf8')), signal);`;
    fs.writeFileSync(path.join(root, "check.mjs"), hang, "utf8");
    const untilEveryProcessIsGone = (signal: string, ...nodeArgs: string[]) => {
      fs.writeFileSync(signalFile, signal, "utf8");
      const ended = spawnSync("sh", ["-c", 'echo $$ > "$0"; exec node "$@"', pidFile, ...nodeArgs, coverageScript, file, "--verify"],
        { cwd: root, encoding: "utf8", timeout: 30_000, env: { ...process.env, TMPDIR: temporary } });
      assert.equal(ended.error, undefined, "a process the check started outlived coverage");
      return ended;
    };
    const soon = "data:text/javascript," + encodeURIComponent("const wait = AbortSignal.timeout; AbortSignal.timeout = ms => wait.call(AbortSignal, ms / 400)");
    const late = untilEveryProcessIsGone("", "--import", soon);
    assert.equal((JSON.parse(late.stdout) as Report).checks["node check.mjs"], "timed out after 600 s");
    assert.match(late.stderr, /node check.mjs: timed out after 600 s/);
    assert.equal(untilEveryProcessIsGone("SIGTERM").status, 143);
    assert.equal(run("ls", temporary).stdout.includes("spec-proof-"), false);
    assert.equal(untilEveryProcessIsGone("SIGKILL").signal, "SIGKILL");
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
