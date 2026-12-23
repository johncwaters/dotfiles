import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

const AUDIT_SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "audit.ts");
const sandbox = fs.mkdtempSync(path.join(os.tmpdir(), "skill-audit-test-"));
const checkout = path.join(sandbox, "checkout");
const env = { ...process.env, HOME: sandbox, XDG_STATE_HOME: path.join(sandbox, "state"), GIT_CONFIG_GLOBAL: path.join(sandbox, "gitconfig") };
const ORIGINAL_ALPHA = "# Alpha\n\nfirst rule\n\nmiddle\n\nlast rule\n";

const git = (...args: string[]): string => execFileSync("git", args, { cwd: checkout, env, encoding: "utf8" });
const audit = (...args: string[]) => spawnSync("node", [AUDIT_SCRIPT, ...args], { cwd: checkout, env, encoding: "utf8" });
const skillFile = (skill: string): string => path.join(checkout, "ai", "skills", skill, "SKILL.md");
const ledgerPath = path.join(env.XDG_STATE_HOME, "dotfiles", "skill-loop", "ledger.jsonl");
const headCommit = (): string => git("rev-parse", "HEAD").trim();
const onMainline = (skill: string): string => spawnSync("git", ["show", `origin/main:ai/skills/${skill}/SKILL.md`], { cwd: checkout, env, encoding: "utf8" }).stdout;

function commitAll(message: string): void {
  git("add", "-A");
  git("commit", "-qm", message);
}

function passAudit(attempt: string, skill: string): void {
  fs.mkdirSync(path.dirname(ledgerPath), { recursive: true });
  fs.appendFileSync(ledgerPath, `${JSON.stringify({ kind: "audit", at: new Date().toISOString(), attempt, skills: [skill], commit: headCommit(), verdict: "PASS", droppedRules: [], reasons: [] })}\n`);
  const auditFolder = path.join(path.dirname(ledgerPath), "audits", `${attempt}-${headCommit().slice(0, 12)}`);
  fs.mkdirSync(auditFolder, { recursive: true });
  fs.writeFileSync(path.join(auditFolder, "scores.json"), JSON.stringify([{ skill, figures: { quality: "1.000 -> 1.000", tokens: "200 -> 100, ratio 0.50" } }]));
}

function startAttempt(attempt: string, skill: string): void {
  git("fetch", "-q", "origin");
  git("switch", "-q", "--no-track", "-c", attempt, "origin/main");
  fs.appendFileSync(skillFile(skill), `\n${attempt}\n`);
  commitAll(`refactor(${skill}): slim more\n\nTicket: skill-loop/${attempt}`);
}

function assertRefused(reason: RegExp): void {
  const promoted = audit("promote");
  assert.equal(promoted.status, 1);
  assert.match(promoted.stderr, reason);
}

before(() => {
  fs.writeFileSync(env.GIT_CONFIG_GLOBAL, "[user]\n\tname = Test\n\temail = test@example.com\n[init]\n\tdefaultBranch = main\n");
  execFileSync("git", ["init", "-q", "--bare", path.join(sandbox, "origin.git")], { env });
  execFileSync("git", ["clone", "-q", path.join(sandbox, "origin.git"), checkout], { env, stdio: "ignore" });
  const landScript = path.join(sandbox, ".claude", "skills", "landing", "land.ts");
  fs.mkdirSync(path.dirname(landScript), { recursive: true });
  fs.writeFileSync(landScript, `import { execFileSync } from "node:child_process";
execFileSync("git", ["rebase", "-q", "origin/main"]);
execFileSync("git", ["push", "-q", "origin", "HEAD:main"]);
console.log(JSON.stringify({ outcome: "NOTHING_TO_COMMIT", promoted: ["main"] }));
process.exitCode = 13;
`);
  for (const [skill, text] of [["alpha", ORIGINAL_ALPHA], ["beta", "# Beta\n"], ["gamma", "# Gamma\n"]] as const) {
    fs.mkdirSync(path.dirname(skillFile(skill)), { recursive: true });
    fs.writeFileSync(skillFile(skill), text);
  }
  fs.writeFileSync(path.join(checkout, "GLOSSARY.md"), "# Glossary\n");
  fs.mkdirSync(path.join(checkout, "profiles"));
  fs.writeFileSync(path.join(checkout, "profiles", "README.md"), "# Profiles\n");
  commitAll("chore: seed");
  git("tag", "skill-loop-start");
  fs.writeFileSync(skillFile("alpha"), ORIGINAL_ALPHA.replace("first rule\n\n", ""));
  commitAll("refactor(alpha): slim\n\nTicket: skill-loop/alpha-1");
  fs.rmSync(path.dirname(skillFile("beta")), { recursive: true });
  commitAll("refactor(beta): retire\n\nTicket: skill-loop/beta-1");
  fs.appendFileSync(skillFile("alpha"), "\nrule added by hand\n");
  commitAll("feat(alpha): add a rule by hand");
  git("push", "-q", "--tags", "origin", "main");
});

after(() => fs.rmSync(sandbox, { recursive: true, force: true }));

test("a change without a passing audit is not promoted, and one that landed anyway is listed", () => {
  const verified = audit("verify");
  assert.equal(verified.status, 1);
  assert.deepEqual(verified.stdout.match(/(alpha|beta)-1(?=:)/g)?.sort(), ["alpha-1", "beta-1"]);

  startAttempt("gamma-1", "gamma");
  assertRefused(/has not passed exactly this commit/);
});

test("rollback restores the loop's changes, keeps edits made by hand, and holds the skill", () => {
  assert.equal(audit("rollback", "alpha").status, 0);
  assert.equal(onMainline("alpha"), `${ORIGINAL_ALPHA}\nrule added by hand\n`);
  assert.equal(onMainline("beta"), "");

  assert.equal(audit("rollback", "all").status, 0);
  assert.equal(onMainline("beta"), "# Beta\n");
  assert.equal(onMainline("alpha"), `${ORIGINAL_ALPHA}\nrule added by hand\n`);
  assert.equal(audit("verify").status, 0);

  startAttempt("alpha-2", "alpha");
  passAudit("alpha-2", "alpha");
  assertRefused(/alpha was rolled back and is held/);
});

test("a change put back by reverting its rollback can be rolled back again", () => {
  git("switch", "-q", "--detach", "origin/main");
  const rollbackOfBeta = git("log", "-1", "--format=%H", "--", "ai/skills/beta/SKILL.md").trim();
  git("revert", "--no-edit", rollbackOfBeta);
  git("push", "-q", "origin", "HEAD:main");
  assert.equal(onMainline("beta"), "");
  assert.match(audit("verify").stdout, /UNAUDITED \w+ beta-1/);

  assert.equal(audit("rollback", "beta").status, 0);
  assert.equal(onMainline("beta"), "# Beta\n");
});

test("only the exact audited commit lands, and only while main still holds the version it was measured against", () => {
  fs.appendFileSync(ledgerPath, `${JSON.stringify({ kind: "release", at: new Date(Date.now() + 5000).toISOString(), skill: "*" })}\n`);

  startAttempt("gamma-2", "gamma");
  passAudit("gamma-2", "gamma");
  git("commit", "-q", "--amend", "-m", "refactor(gamma): another message\n\nTicket: skill-loop/gamma-2");
  assertRefused(/has not passed exactly this commit/);

  startAttempt("gamma-3", "gamma");
  passAudit("gamma-3", "gamma");
  git("switch", "-q", "--detach", "origin/main");
  fs.writeFileSync(skillFile("gamma"), "# Gamma, changed by hand\n");
  commitAll("feat(gamma): change by hand");
  git("push", "-q", "origin", "HEAD:main");
  git("switch", "-q", "gamma-3");
  assertRefused(/main changed the same skill/);

  startAttempt("gamma-4", "gamma");
  passAudit("gamma-4", "gamma");
  assert.match(audit("promote").stdout, /^PROMOTED gamma-4/);
  assert.match(onMainline("gamma"), /gamma-4/);
  assert.match(git("log", "-1", "--format=%(trailers)", "origin/main"), /^Skill-Loop-Held-Out: gamma quality 1\.000 -> 1\.000; tokens 200 -> 100, ratio 0\.50\nSkill-Loop-Audit: PASS /m);
  assert.match(audit("verify").stdout, /VERIFIED/);
});

test("a loop change that landed without its ticket is still listed and rolled back", () => {
  git("fetch", "-q", "origin");
  git("switch", "-q", "--detach", "origin/main");
  fs.appendFileSync(skillFile("gamma"), "\nsneaked past\n");
  commitAll("refactor(gamma): sneak past");
  git("push", "-q", "origin", "HEAD:main");
  const treeId = git("rev-parse", "HEAD:ai/skills/gamma").trim();
  fs.appendFileSync(ledgerPath, `${JSON.stringify({ kind: "applied", at: new Date().toISOString(), attempt: "gamma-5", treeIdBySkill: { gamma: treeId } })}\n`);

  const commit = headCommit().slice(0, 12);
  assert.match(audit("verify").stdout, new RegExp(`UNAUDITED ${commit} without a ticket`));
  assert.equal(audit("rollback", commit).status, 0);
  assert.doesNotMatch(onMainline("gamma"), /sneaked past/);
});

test("a change that repeats a private case is refused before the auditor is asked", () => {
  const privateCase = path.join(path.dirname(ledgerPath), "cases", "gamma", "heldout", "lost-orders", "prompt.md");
  fs.mkdirSync(path.dirname(privateCase), { recursive: true });
  fs.writeFileSync(privateCase, "Hey, the bakery on Fifth lost nine orders on Monday.\n");

  startAttempt("gamma-6", "gamma");
  assert.match(audit("change").stderr, /no held-out keep/);
  fs.appendFileSync(skillFile("gamma"), "\nExample: \"the bakery on Fifth lost nine orders\"\n");
  git("commit", "-aq", "--amend", "--no-edit");
  assert.match(audit("change").stderr, /copied from a private case[^]*bakery on fifth lost nine/);
  git("commit", "-q", "--amend", "-m", "refactor(gamma): slim\n\nSkill-Loop-Audit: PASS by the worker\n\nTicket: skill-loop/gamma-6");
  assert.match(audit("change").stderr, /which only promote writes/);
});
