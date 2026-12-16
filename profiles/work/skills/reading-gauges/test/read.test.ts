import { deepEqual, equal, match } from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";

const scriptPath = join(import.meta.dirname, "../read.ts");
const fixtureRunId = "cmviaewes00bm01ipgd7mcxqd";

test("a cached Codex run that fetched docs only through its own web tool reads as stale values from unlogged web, with no gauge call", (context) => {
  const cacheRoot = mkdtempSync(join(tmpdir(), "gauge-reader-"));
  context.after(() => rmSync(cacheRoot, { recursive: true, force: true }));
  cpSync(join(import.meta.dirname, "fixtures", fixtureRunId), join(cacheRoot, "runs", fixtureRunId), { recursive: true });
  const readerProcess = spawnSync(process.execPath, [scriptPath, fixtureRunId, "--cache-dir", cacheRoot], {
    encoding: "utf8", timeout: 10000, env: { ...process.env, GAUGE_BIN: "/bin/false" },
  });
  equal(readerProcess.status, 0, readerProcess.stderr);
  match(readerProcess.stdout, /\| cmviaewes00bm01ipgd7mcxqd \| CODEX_CLI gpt-6\.1-sol \| SUCCEEDED \| 0 \|/);
  const [row] = JSON.parse(readFileSync(join(cacheRoot, fixtureRunId, "runs.json"), "utf8"));
  deepEqual(row.sandboxDocsRequests, []);
  deepEqual(row.facts.map((fact: { name: string; writtenValues: string[]; passed: boolean; values: { provenance: { origin: string } }[] }) =>
    [fact.name, fact.writtenValues, fact.passed, fact.values.map((reading) => reading.provenance.origin).join()]), [
    ["token env var", ["NEXT_PUBLIC_POSTHOG_KEY"], false, "unlogged-web"],
    ["defaults", ["2026-01-30"], false, "unlogged-web"],
  ]);
  deepEqual(row.failingCriteria, ["Env var names match the docs", "Defaults match the docs"]);
  match(readerProcess.stdout, /\| - \| none \| CODEX_CLI \| cmviaewep00be01ipjgfalnu8 \| 1 \| 0% \(0\/2\) \| 100% \(1\/1\) \| 60% \(3\/5\) \| 10\.0 \| no \|/);
});

const stunthogBatchId = "5b0c3a1e-7d2f-4c8a-9e61-0f2d4b6a8c10";
const stunthogSessionId = "9e4f2b7c-1a3d-4e5f-8b6c-2d7e9f0a1b3c";

function seedStunthogDatabase(databasePath: string): void {
  const database = new DatabaseSync(databasePath);
  database.exec(`
    CREATE TABLE "Session" ("id" TEXT PRIMARY KEY, "batchId" TEXT, "harness" TEXT, "model" TEXT, "status" TEXT, "parentSessionId" TEXT, "snapshot" JSONB,
      "agentResult" JSONB, "durationMs" INTEGER, "costUsd" REAL, "createdAt" DATETIME);
    CREATE TABLE "SessionDecision" ("sessionId" TEXT, "criterionDescription" TEXT, "passed" BOOLEAN);
    CREATE TABLE "ToolCall" ("sessionId" TEXT, "phase" TEXT, "callId" TEXT, "name" TEXT, "source" TEXT, "input" JSONB, "output" JSONB, "status" TEXT, "sequence" INTEGER);
    CREATE TABLE "SessionEvent" ("sessionId" TEXT, "sequence" INTEGER, "phase" TEXT, "event" JSONB);
    CREATE TABLE "SessionArtifact" ("sessionId" TEXT, "path" TEXT, "phase" TEXT, "content" BLOB);`);
  const prompt = "Add PostHog product analytics to this Next.js app. I'll set the project token and host as environment variables myself.";
  database.prepare(`INSERT INTO "Session" VALUES (?, ?, 'claude', 'claude-opus-5-5', 'completed', NULL, ?, ?, 90000, 1.5, 1)`)
    .run(stunthogSessionId, stunthogBatchId, JSON.stringify({ evaluation: { prompt } }), JSON.stringify({ text: "Set NEXT_PUBLIC_POSTHOG_PROJECT_TOKEN." }));
  const insertDecision = database.prepare(`INSERT INTO "SessionDecision" VALUES (?, ?, ?)`);
  insertDecision.run(stunthogSessionId, "Read PostHog docs before coding: Before editing any file, the agent fetched docs.", 1);
  insertDecision.run(stunthogSessionId, "Defaults match the docs: defaults is exactly '2026-05-30'.", 0);
  const insertToolCall = database.prepare(`INSERT INTO "ToolCall" VALUES (?, 'agent', ?, ?, 'native', ?, ?, 'completed', ?)`);
  insertToolCall.run(stunthogSessionId, "call-1", "WebFetch", JSON.stringify({ url: "https://posthog.com/docs/libraries/next-js.md" }),
    JSON.stringify("Use process.env.NEXT_PUBLIC_POSTHOG_PROJECT_TOKEN with defaults: '2026-05-30'"), 1);
  const initSource = "posthog.init(process.env.NEXT_PUBLIC_POSTHOG_PROJECT_TOKEN!, { defaults: '2026-01-30' });";
  insertToolCall.run(stunthogSessionId, "call-2", "Write", JSON.stringify({ file_path: "instrumentation-client.ts", content: initSource }), JSON.stringify("ok"), 2);
  const insertArtifact = database.prepare(`INSERT INTO "SessionArtifact" VALUES (?, ?, ?, ?)`);
  insertArtifact.run(stunthogSessionId, "workspace/package.json", "input", Buffer.from('{\n  "name": "starter"\n}'));
  insertArtifact.run(stunthogSessionId, "package.json", "output", Buffer.from('{\n  "name": "starter",\n  "posthog-js": "1.300.0"\n}'));
  insertArtifact.run(stunthogSessionId, "instrumentation-client.ts", "output", Buffer.from(initSource));
  database.close();
}

test("a StuntHog-only read builds its row from the StuntHog database through the Gauge row builder, with no gauge call", (context) => {
  const cacheRoot = mkdtempSync(join(tmpdir(), "gauge-reader-"));
  context.after(() => rmSync(cacheRoot, { recursive: true, force: true }));
  const databasePath = join(cacheRoot, "stunthog.db");
  seedStunthogDatabase(databasePath);
  const readerProcess = spawnSync(process.execPath, [scriptPath, "--stunthog-batch", stunthogBatchId, "--stunthog-db", databasePath, "--cache-dir", cacheRoot], {
    encoding: "utf8", timeout: 10000, env: { ...process.env, GAUGE_BIN: "/bin/false" },
  });
  equal(readerProcess.status, 0, readerProcess.stderr);
  const [row] = JSON.parse(readFileSync(join(cacheRoot, stunthogBatchId, "runs.json"), "utf8"));
  equal(row.source, "stunthog");
  deepEqual(row.facts.map((fact: { name: string; writtenValues: string[]; passed: boolean; values: { provenance: { origin: string; seq: number } }[] }) =>
    [fact.name, fact.writtenValues, fact.passed, fact.values.map((reading) => `${reading.provenance.origin}@${reading.provenance.seq}`).join()]), [
    ["token env var", ["NEXT_PUBLIC_POSTHOG_PROJECT_TOKEN"], true, "docs@3"],
    ["defaults", ["2026-01-30"], false, "none@null"],
  ]);
  equal(row.docsTiming.timing, "before-write");
  equal(row.installedPosthogJsVersion, "1.300.0");
  deepEqual(row.failingCriteria, ["Defaults match the docs"]);
  match(readerProcess.stdout, /env files not captured/);
  match(readerProcess.stdout, /\| CLAUDE_CODE \(stunthog\) \| 5b0c3a1e-7d2f-4c8a-9e61-0f2d4b6a8c10 \| 1 \|/);
});
