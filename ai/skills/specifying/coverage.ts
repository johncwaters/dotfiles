import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { Git } from "../landing/lib/git.ts";
import { clearGitSelection, collectRefusalErrors, renderIntent } from "./cut.ts";
import { coverage } from "./lib/build-plan.ts";
import type { Proof } from "./lib/build-plan.ts";
import type { Unit } from "./lib/graph.ts";
import { readSpec } from "./lib/read-spec.ts";

type Intent = ReturnType<typeof renderIntent>;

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

function integrated(git: Git, base: string | null): Set<string> {
  if (git.isHeadUnborn()) return new Set();
  if (base && git.run(["merge-base", "--is-ancestor", base, "HEAD"]).code !== 0) throw new Error("Intent base is outside HEAD history");
  const log = git.run(["log", base ? base + "..HEAD" : "HEAD", "--format=%(trailers:key=Ticket,valueonly)"]);
  if (log.code !== 0) throw new Error(log.stderr);
  return new Set(log.stdout.split(/\r?\n/).map(line => line.trim()));
}

function runCheck(run: string, cwd: string): boolean {
  const [command, ...args] = run.trim().split(/\s+/);
  if (!command) throw new Error("Empty command");
  const checkProcess = spawnSync(command, args, { cwd, stdio: ["ignore", 2, 2] });
  if (checkProcess.error) throw checkProcess.error;
  return checkProcess.status === 0;
}

function verifyTickets(intent: Intent, landed: Set<string>, cwd?: string) {
  const proof = new Map<Unit["id"], Proof>();
  const passed = new Map<string, boolean>();
  function ticketProof(ticket: Intent["tickets"][number]): Proof {
    if (!landed.has(intent.name + "/" + ticket.id)) return "pending";
    if (!cwd || !ticket.checks.length) return "unchecked";
    if (ticket.dependsOn.some(id => proof.get(id) !== "verified")) return "blocked";
    for (const { run } of ticket.checks) {
      if (!passed.has(run)) passed.set(run, runCheck(run, cwd));
    }
    return ticket.checks.every(({ run }) => passed.get(run)) ? "verified" : "failed";
  }
  for (const ticket of intent.tickets) proof.set(ticket.id, ticketProof(ticket));
  return { proof, passed };
}

function reportCoverage(specPath: string, shouldVerify: boolean) {
  clearGitSelection();
  const { spec, report } = readSpec(specPath);
  if (!spec) throw new Error(report.errors.join("\n"));
  const errors = collectRefusalErrors(spec);
  if (errors.length) throw new Error(errors.join("\n"));
  if (fs.realpathSync(spec.repoRoot) !== fs.realpathSync(process.cwd())) throw new Error("Run in the spec worktree");
  const intent = renderIntent(spec, specPath);
  const base = readBase(path.join(path.dirname(specPath), intent.name + ".intent.json"), intent);
  const git = new Git(spec.repoRoot);
  const landed = integrated(git, base);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "spec-proof-"));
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
    const { proof, passed } = verifyTickets(intent, landed, shouldVerify ? checkout : undefined);
    if (shouldVerify) {
      isolated(["add", "-A"]);
      if (isolated(["write-tree"]) !== tree || git.workingTreeOid(path.join(dir, "after")) !== tree) {
        for (const id of proof.keys()) proof.set(id, "stale");
      }
    }
    return { ...coverage(spec, proof), tree, tickets: Object.fromEntries(proof), checks: Object.fromEntries(passed) };
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

const [, , file, option] = process.argv;
if (!file || (option && option !== "--verify")) throw new Error("coverage.ts <spec.json> [--verify]");
const report = reportCoverage(path.resolve(file), option === "--verify");
process.stdout.write(JSON.stringify(report) + "\n");
if (option && Object.values(report.tickets).some(state => state !== "verified")) process.exitCode = 1;
