import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { Git } from "../landing/lib/git.ts";
import { parseLanded } from "./archive.ts";
import { clearGitSelection, collectRefusalErrors, renderIntent } from "./cut.ts";
import { coverage } from "./lib/build-plan.ts";
import type { Proof } from "./lib/build-plan.ts";
import type { Unit } from "./lib/graph.ts";
import { readSpec } from "./lib/read-spec.ts";

type Intent = ReturnType<typeof renderIntent>;
type Outcome = "passed" | `exit ${number}` | `killed by ${string}` | `timed out after ${number} s`;

const CHECK_LIMIT_S = 600;
const SETUP = "script/setup";
const GROUP_REAPER = '(cat <&3 >&2; kill -KILL 0) & exec "$@" 3<&-';

function readBase(file: string, intent: Intent): string | null {
  const saved: unknown = JSON.parse(fs.readFileSync(file, "utf8"));
  if (!saved || typeof saved !== "object" || !("version" in saved) || saved.version !== 1 || !("base" in saved)) {
    throw new Error("Expected a version 1 intent");
  }
  if (saved.base !== null && (typeof saved.base !== "string" || !/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(saved.base))) {
    throw new Error("Missing Git baseline");
  }
  validateInventory(saved, intent);
  validateTickets(saved, intent);
  return saved.base;
}

function validateInventory(saved: object, intent: Intent): void {
  if (!("build" in saved) || !saved.build || typeof saved.build !== "object") throw new Error("Missing plan");
  const plan = saved.build;
  if (!("source" in plan) || plan.source !== intent.build.source || !("items" in plan) ||
      JSON.stringify(plan.items) !== JSON.stringify(intent.build.items)) throw new Error("Inventory changed since cut");
}

function validateTickets(saved: object, intent: Intent): void {
  if (!("tickets" in saved) || !Array.isArray(saved.tickets) || saved.tickets.length !== intent.tickets.length) throw new Error("Ticket list changed");
  const tickets: unknown[] = saved.tickets;
  for (const [index, { writeScopes, ...ticket }] of intent.tickets.entries()) {
    const stored = tickets[index];
    if (!stored || typeof stored !== "object") throw new Error("Missing ticket");
    for (const [key, value] of Object.entries(ticket)) {
      if (JSON.stringify(Reflect.get(stored, key)) !== JSON.stringify(value)) throw new Error("Ticket changed since cut");
    }
  }
}

function integrated(git: Git, base: string | null, intent: Intent, named: ReadonlyMap<string, string>): Set<string> {
  if (git.isHeadUnborn()) return new Set();
  if (base && git.run(["merge-base", "--is-ancestor", base, "HEAD"]).code !== 0) throw new Error("Intent base is outside HEAD history");
  const log = git.run(["log", base ? base + "..HEAD" : "HEAD", "--format=%H%n%(trailers:key=Ticket,valueonly)"]);
  if (log.code !== 0) throw new Error(log.stderr);
  const lines = log.stdout.split(/\r?\n/).map(line => line.trim());
  const landed = new Set(lines.filter(line => line.includes("/")));
  for (const [unit, sha] of named) {
    if (!intent.tickets.some(ticket => ticket.id === unit)) throw new Error(`--landed ${unit}=${sha} names no ticket of ${intent.name}`);
    if (!/^[0-9a-f]{7,64}$/.test(sha) || !lines.some(line => line.startsWith(sha))) throw new Error(`--landed ${unit}=${sha} names no commit made since the cut`);
    landed.add(intent.name + "/" + unit);
  }
  return landed;
}

let stopCheck = () => {};

function exitOutcome(code: number | null, signal: string | null): Outcome {
  if (code === null) return `killed by ${signal}`;
  return code === 0 ? "passed" : `exit ${code}`;
}

async function runCheck(run: string, cwd: string): Promise<Outcome> {
  const [command, ...args] = run.trim().split(/\s+/);
  if (!command) throw new Error("Empty command");
  const check = spawn("sh", ["-c", GROUP_REAPER, "sh", command, ...args], { cwd, stdio: ["ignore", 2, 2, "pipe"], detached: true });
  stopCheck = () => {
    if (check.pid === undefined) return;
    try {
      process.kill(-check.pid, "SIGKILL");
    } catch (error) {
      if ((error as { code?: string }).code !== "ESRCH") throw error;
    }
  };
  const limit = AbortSignal.timeout(CHECK_LIMIT_S * 1000);
  try {
    const [code, signal] = await once(check, "exit", { signal: limit });
    return exitOutcome(code, signal);
  } catch (error) {
    if (!limit.aborted) throw error;
    return `timed out after ${CHECK_LIMIT_S} s`;
  } finally {
    stopCheck();
    stopCheck = () => {};
  }
}

async function verifyTickets(intent: Intent, landed: Set<string>, cwd?: string) {
  const proof = new Map<Unit["id"], Proof>();
  const outcomes = new Map<string, Outcome>();
  async function passes(run: string, directory: string): Promise<boolean> {
    const outcome = outcomes.get(run) ?? await runCheck(run, directory);
    if (!outcomes.has(run) && outcome !== "passed") process.stderr.write(`coverage: ${run}: ${outcome}\n`);
    outcomes.set(run, outcome);
    return outcome === "passed";
  }
  async function ticketProof(ticket: Intent["tickets"][number]): Promise<Proof> {
    if (!landed.has(intent.name + "/" + ticket.id)) return "pending";
    if (!cwd || !ticket.checks.length) return "unchecked";
    if (ticket.dependsOn.some(id => proof.get(id) !== "verified")) return "blocked";
    if (fs.statSync(path.join(cwd, SETUP), { throwIfNoEntry: false })?.isFile() && !await passes(SETUP, cwd)) return "failed";
    let hasPassed = true;
    for (const { run } of ticket.checks) hasPassed = await passes(run, cwd) && hasPassed;
    return hasPassed ? "verified" : "failed";
  }
  for (const ticket of intent.tickets) proof.set(ticket.id, await ticketProof(ticket));
  return { proof, outcomes };
}

async function reportCoverage(specPath: string, shouldVerify: boolean, named: ReadonlyMap<string, string>) {
  clearGitSelection();
  const { spec, report } = readSpec(specPath);
  if (!spec) throw new Error(report.errors.join("\n"));
  const errors = collectRefusalErrors(spec);
  if (errors.length) throw new Error(errors.join("\n"));
  if (fs.realpathSync(spec.repoRoot) !== fs.realpathSync(process.cwd())) throw new Error("Run in the spec worktree");
  const intent = renderIntent(spec, specPath);
  const base = readBase(path.join(path.dirname(specPath), intent.name + ".intent.json"), intent);
  const git = new Git(spec.repoRoot);
  const landed = integrated(git, base, intent, named);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "spec-proof-"));
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) {
    process.once(signal, () => {
      stopCheck();
      fs.rmSync(dir, { recursive: true, force: true });
      process.exit(128 + os.constants.signals[signal]);
    });
  }
  try {
    const index = path.join(dir, "index");
    const tree = git.workingTreeOid(index);
    if (!tree) throw new Error("Cannot fingerprint the working tree");
    const checkout = path.join(dir, "snapshot");
    fs.mkdirSync(checkout);
    const env = { GIT_WORK_TREE: checkout, GIT_INDEX_FILE: index };
    const isolated = (args: string[]) => {
      const gitProcess = git.run(args, { env });
      if (gitProcess.code !== 0) throw new Error(gitProcess.stderr);
      return gitProcess.stdout.trim();
    };
    if (shouldVerify) isolated(["checkout-index", "--all", "--force"]);
    const { proof, outcomes } = await verifyTickets(intent, landed, shouldVerify ? checkout : undefined);
    if (shouldVerify) {
      isolated(["add", "-A"]);
      if (isolated(["write-tree"]) !== tree || git.workingTreeOid(path.join(dir, "after")) !== tree) {
        for (const id of proof.keys()) proof.set(id, "stale");
      }
    }
    return { ...coverage(spec, proof), tree, tickets: Object.fromEntries(proof), checks: Object.fromEntries(outcomes) };
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

const [, , file, ...options] = process.argv;
const shouldVerify = options[0] === "--verify";
const landedArgs = shouldVerify ? options.slice(1) : options;
if (!file || landedArgs.length % 2 || landedArgs.some((arg, index) => index % 2 ? !/^U\d+=/.test(arg) : arg !== "--landed")) {
  throw new Error("coverage.ts <spec.json> [--verify] [--landed <unit>=<sha>]...");
}
const report = await reportCoverage(path.resolve(file), shouldVerify, parseLanded(landedArgs));
process.stdout.write(JSON.stringify(report) + "\n");
if (shouldVerify && Object.values(report.tickets).some(state => state !== "verified")) process.exitCode = 1;
