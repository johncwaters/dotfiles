import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, isAbsolute } from "node:path";
import { isObject, isSessionEntry, readRetroLedger } from "./lib/ledger.ts";
import type { SessionEntry } from "./lib/ledger.ts";

const REQUIRED_LISTS = ["incidents", "prompts", "specPaths", "editedFiles", "slowCommands"];

function repositoryOf(cwd: unknown): string | null {
  if (typeof cwd !== "string" || !isAbsolute(cwd)) return null;
  const gitProcess = spawnSync("git", ["-C", cwd, "rev-parse", "--path-format=absolute", "--git-common-dir"], { encoding: "utf8", timeout: 2000 });
  const commonDirectory = gitProcess.stdout?.trim();
  if (gitProcess.error || gitProcess.status !== 0 || !commonDirectory || !isAbsolute(commonDirectory)) return null;
  return dirname(commonDirectory);
}

function sessionOf(digest: unknown, ledgerSessions: SessionEntry[]) {
  if (!isObject(digest) || !REQUIRED_LISTS.every((field) => Array.isArray(digest[field]))) throw new Error("supply the JSON digest.ts printed");
  const { sessionId, transcriptPath, counts } = digest;
  const repo = repositoryOf(digest.cwd) ?? ledgerSessions.find((session) => session.sessionId === sessionId)?.repo ?? null;
  const session = { sessionId, transcriptPath, repo, incidentCount: (digest.incidents as unknown[]).length, counts };
  if (!isSessionEntry({ ...session, v: 1, kind: "session", at: new Date().toISOString(), reviewed: true })) throw new Error("the digest lacks a session id, transcript path, or counts");
  return session;
}

try {
  const [digestPath, option, ...unexpected] = process.argv.slice(2);
  const isNothingToReview = option === "--nothing-to-review";
  if (!digestPath || unexpected.length > 0 || (option !== undefined && !isNothingToReview)) throw new Error("supply <digest.json> [--nothing-to-review]");
  const parsedDigest: unknown = JSON.parse(readFileSync(digestPath, "utf8"));
  const digests: unknown[] = Array.isArray(parsedDigest) ? parsedDigest : [parsedDigest];
  if (digests.length === 0) throw new Error("the digest holds no sessions");
  const ledgerSessions = readRetroLedger().sessions;
  const sessions = digests.map((digest) => sessionOf(digest, ledgerSessions));
  const isReviewable = digests.some((digest) => Object.values(digest as object).some((field) => Array.isArray(field) && field.length > 0));
  if (isNothingToReview && isReviewable) throw new Error("--nothing-to-review: the digest holds something to judge");
  const sessionIds = sessions.map((session) => session.sessionId);
  process.stdout.write(`${JSON.stringify({
    report: {
      v: 1, sessionIds, outcome: isNothingToReview ? "nothing-durable" : "unjudged",
      proposals: [], reported: [], generatedAt: new Date().toISOString(),
    },
    sightings: Object.fromEntries(sessionIds.map((sessionId) => [sessionId, []])),
    sessions,
  }, null, 1)}\n`);
} catch (error) {
  process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`);
  process.exitCode = 2;
}
