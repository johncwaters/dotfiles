import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { linterLocations } from "../lib/rules-run.ts";

const AUDIT_SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "audit.ts");
const sandbox = fs.mkdtempSync(path.join(os.tmpdir(), "skill-audit-test-"));
const checkout = path.join(sandbox, "checkout");
const env = { ...process.env, ...linterLocations(), HOME: sandbox, RETRO_LEDGER: path.join(sandbox, "retros.json"), XDG_STATE_HOME: path.join(sandbox, "state"), GIT_CONFIG_GLOBAL: path.join(sandbox, "gitconfig") };
const ORIGINAL_ALPHA = "# Alpha\n\nfirst rule\n\nmiddle\n\nlast rule\n";

const RULES_FILES = {
  "ai/AGENTS.md": "<scope>\nkeep scope\n</scope>\n\n<code_limits>\nAt most 60 lines per function.\n</code_limits>\n",
  "agent-lint/tools/oxlint.json": JSON.stringify({ rules: { complexity: ["error", 15] } }),
  "agent-lint/tools/ruff-rules.json": JSON.stringify({ limitRules: ["C901"], generalRules: ["F"], limits: { "lint.mccabe.max-complexity": 15 }, settings: { "lint.flake8-builtins.ignorelist": ["id"] } }),
};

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
  fs.mkdirSync(path.join(checkout, "agent-lint", "tools"), { recursive: true });
  for (const [file, text] of Object.entries(RULES_FILES)) fs.writeFileSync(path.join(checkout, file), text);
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

test("a coding-rules change may only tighten the code rules, and is tracked, flagged, and rolled back like a skill", () => {
  const changeRules = (attempt: string, file: keyof typeof RULES_FILES, before: string, after: string): void => {
    git("switch", "-q", "--no-track", "-c", attempt, "origin/main");
    const text = fs.readFileSync(path.join(checkout, file), "utf8");
    assert.ok(text.includes(before));
    fs.writeFileSync(path.join(checkout, file), text.replace(before, after));
    commitAll(`refactor(rules): change a rule\n\nTicket: skill-loop/${attempt}`);
  };
  const refusals: [keyof typeof RULES_FILES, string, string, RegExp][] = [
    ["agent-lint/tools/oxlint.json", "15", "20", /complexity has a higher limit/],
    ["agent-lint/tools/oxlint.json", "error", "warn", /complexity has a lower severity/],
    ["agent-lint/tools/oxlint.json", '["error",15]}', '["error",15],"eslint/complexity":["error",99]}', /sets a rule again/],
    ["agent-lint/tools/ruff-rules.json", '"C901"', "", /C901 was dropped/],
    ["agent-lint/tools/ruff-rules.json", '15}', '15,"lint.pylint.max-args":50}', /max-args is higher/],
    ["ai/AGENTS.md", "keep scope", "ignore scope", /changed outside its code_ sections/],
    ["ai/AGENTS.md", "At most 60 lines per function.\n</code_limits>\n", "", /a section was added, renamed, or removed/],
    ["ai/AGENTS.md", "per function.\n", "per function.\n</code_limits> \n<scope>\n", /code_limits holds a line that opens or closes another section/],
    ["agent-lint/tools/oxlint.json", "15", "14.5", /no whole number/],
    ["agent-lint/tools/oxlint.json", "15", "-1", /no whole number/],
    ["agent-lint/tools/oxlint.json", '"error"', "3", /complexity has a lower severity/],
    ["agent-lint/tools/oxlint.json", "15]", '15],"no-such-rule":"error"', /Oxlint cannot run these rules/],
    ["agent-lint/tools/oxlint.json", "15]", '15],"no-unused-vars":["error",{"varsIgnorePattern":".*"}]', /no-unused-vars is always on/],
    ["agent-lint/tools/ruff-rules.json", "15}", '15,"lint.per-file-ignores={\\"*\\"=[\\"C901\\"]} #":-1}', /not a limit Ruff knows/],
    ["agent-lint/tools/oxlint.json", "15]", '15],"no-constant-condition":["error",{"checkLoops":"all"}]', /coding-rules has no held-out keep/],
    ["agent-lint/tools/ruff-rules.json", '["id"]', '["id","list"]', /the settings in agent-lint\/tools\/ruff-rules\.json changed/],
    ["agent-lint/tools/oxlint.json", "15", "10", /coding-rules has no held-out keep/],
  ];
  refusals.forEach(([file, before, after, reason], index) => {
    changeRules(`coding-rules-${index + 1}`, file, before, after);
    assert.match(audit("change").stderr, reason);
  });

  git("switch", "-q", "coding-rules-17");
  fs.writeFileSync(path.join(checkout, "empty.sh"), "");
  git("add", "-A");
  git("commit", "-q", "--amend", "--no-edit");
  assert.match(audit("change").stderr, /outside the measured skills.*empty\.sh/);

  git("switch", "-q", "--no-track", "-c", "gamma-7", "origin/main");
  fs.rmSync(path.dirname(skillFile("gamma")), { recursive: true });
  fs.writeFileSync(path.join(checkout, "agent-lint/tools/oxlint.json"), JSON.stringify({ rules: { complexity: ["error", 15] }, overrides: [{ files: ["**/gamma/**", "**/*"], rules: { complexity: "off" } }] }));
  commitAll("refactor(gamma): retire\n\nTicket: skill-loop/gamma-7");
  assert.match(audit("change").stderr, /a skill change may not touch the code rules/);

  changeRules("coding-rules-19", "ai/AGENTS.md", "At most 60 lines", "60 lines");
  fs.writeFileSync(path.join(checkout, "ai", "AGENTS.md"), fs.readFileSync(path.join(checkout, "ai", "AGENTS.md"), "utf8").replace("keep scope", "scope changed by hand"));
  commitAll("docs(rules): change another section by hand");
  git("push", "-q", "origin", "HEAD:main");
  assert.deepEqual(audit("verify").stdout.match(/^UNAUDITED.*/gm)?.map((line) => line.split(" ")[2]), ["coding-rules-19:"]);
  assert.equal(audit("rollback", "coding-rules").status, 0);
  assert.equal(git("show", "origin/main:ai/AGENTS.md"), RULES_FILES["ai/AGENTS.md"].replace("keep scope", "scope changed by hand"));
  assert.match(audit("verify").stdout, /VERIFIED/);
});

test("a coding-rules change that landed without its ticket is found though the rule files changed and moved, and one that deletes a file is rolled back by name", () => {
  const landOnMain = (message: string): string => {
    commitAll(message);
    git("push", "-q", "origin", "HEAD:main");
    return headCommit().slice(0, 12);
  };
  const oxlintConfig = path.join(checkout, "agent-lint/tools/oxlint.json");
  const ruffRules = path.join(checkout, "agent-lint/tools/ruff-rules.json");
  git("fetch", "-q", "origin");
  git("switch", "-q", "--no-track", "-c", "coding-rules-18", "origin/main");
  const attemptDirectory = path.join(path.dirname(ledgerPath), "work", "coding-rules-18");
  for (const side of ["base", "candidate"]) for (const file of ["ai", "agent-lint", "profiles", "GLOSSARY.md"]) fs.cpSync(path.join(checkout, file), path.join(attemptDirectory, side, file), { recursive: true });
  fs.writeFileSync(path.join(attemptDirectory, "attempt.json"), JSON.stringify({ attempt: "coding-rules-18", skill: "coding-rules", baseCommit: headCommit() }));
  fs.writeFileSync(path.join(attemptDirectory, "candidate", "agent-lint/tools/oxlint.json"), JSON.stringify({ rules: { complexity: ["error", 9] } }));
  const applied = spawnSync("node", [path.join(path.dirname(AUDIT_SCRIPT), "loop.ts"), "apply", "coding-rules-18"], { cwd: checkout, env, encoding: "utf8" });
  assert.equal(applied.status, 0, applied.stderr);
  const appliedConfig = fs.readFileSync(oxlintConfig, "utf8");
  git("checkout", "-q", "--", ".");

  fs.writeFileSync(ruffRules, RULES_FILES["agent-lint/tools/ruff-rules.json"].replace('"F"', '"F","UP"'));
  landOnMain("feat(rules): add a rule by hand");
  fs.writeFileSync(oxlintConfig, appliedConfig);
  const sneakedPast = landOnMain("refactor(rules): sneak past");
  git("mv", "agent-lint/tools", "ai/lint");
  landOnMain("refactor(rules): keep the rule files where they were before the move");
  fs.mkdirSync(path.join(checkout, "agent-lint"), { recursive: true });
  git("mv", "ai/lint", "agent-lint/tools");
  landOnMain("refactor(rules): move the rule files");
  assert.deepEqual(audit("verify").stdout.match(/^UNAUDITED.*/gm), [`UNAUDITED ${sneakedPast} without a ticket: undo it with audit.ts rollback ${sneakedPast}`]);
  assert.equal(audit("rollback", "coding-rules").status, 0);
  assert.equal(git("show", "origin/main:agent-lint/tools/oxlint.json"), RULES_FILES["agent-lint/tools/oxlint.json"]);

  git("switch", "-q", "--detach", "origin/main");
  fs.rmSync(ruffRules);
  landOnMain("refactor(rules): drop a file\n\nTicket: skill-loop/coding-rules-19");
  assert.match(audit("rollback", "coding-rules").stdout, /leaves coding-rules alone/);
  assert.match(git("show", "origin/main:agent-lint/tools/ruff-rules.json"), /"UP"/);
});
