import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { parseLedger } from "../lib/ledger.ts";
import {
  cleanup,
  cloneRepo,
  commitFile,
  gitOutput,
  land,
  landUnstamped,
  makeBareOrigin,
  makeLedgerPath,
  makePolicyRoot,
  makeRepo,
  parkedEntryFixture,
  reviewGatesDirectory,
  runGit,
  runSkillScript,
  seedOrigin,
  SKILL_DIR,
  stamp,
  tryGit,
  VALID_MESSAGE,
  writeExecutable,
  writeFile,
  writeOriginHook,
} from "./helpers.ts";

function rejectUpdateHook(branch: string): string {
  return [
    "#!/bin/sh",
    'ref_name="$1"',
    `if [ "$ref_name" != "refs/heads/${branch}" ]; then`,
    "  exit 0",
    "fi",
    `echo "rejecting ${branch}" >&2`,
    "exit 1",
    "",
  ].join("\n");
}

test("promotion rebases a feature branch onto main and pushes one mainline ref", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    writeFile(local, "base.txt", "base\nfeature change\n");
    const { result } = land(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(result.branchPushed, false);
    assert.equal(gitOutput(local, ["rev-parse", "main"]), result.commit);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), result.commit);
    assert.notEqual(tryGit(origin, ["rev-parse", "-q", "--verify", "feature"]), 0);
    assert.equal(gitOutput(local, ["rev-parse", "--abbrev-ref", "HEAD"]), "feature");
  } finally {
    cleanup(origin, seed, local);
  }
});

test("an unstamped tree is NOT_REVIEWED and a live MEDIUM on the stamp withholds promotion", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    const mainBefore = gitOutput(origin, ["rev-parse", "main"]);
    writeFile(local, "base.txt", "base\nfeature change\n");
    const unreviewed = landUnstamped(local, ["--promote"], VALID_MESSAGE);
    assert.equal(unreviewed.result.outcome, "NOT_REVIEWED");
    assert.equal(unreviewed.code, 31);
    assert.deepEqual(unreviewed.result.next, { action: "runGate", gate: "gating-reviews", then: "landing" });

    const mediumFinding = { severity: "MEDIUM", file: "base.txt", summary: "drops the base line" };
    assert.equal(stamp(local, ["base.txt"], { liveFindings: [mediumFinding] }).code, 0);
    const withheld = landUnstamped(local, ["--promote"], VALID_MESSAGE);
    assert.equal(withheld.result.outcome, "PROMOTE_WITHHELD");
    assert.equal(withheld.code, 32);
    assert.deepEqual(withheld.result.findings, ["MEDIUM base.txt: drops the base line"]);
    assert.deepEqual(withheld.result.next, { action: "fixAndRerun", fix: "finding", items: ["MEDIUM base.txt: drops the base line"] });
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBefore);
    assert.equal(gitOutput(origin, ["rev-parse", "feature"]), withheld.result.commit);

    writeFile(local, "base.txt", "base\nfeature change, keeping the base line\n");
    assert.equal(stamp(local, ["base.txt"]).code, 0);
    const fixed = landUnstamped(local, ["--promote"], VALID_MESSAGE);
    assert.equal(fixed.result.outcome, "COMMITTED");
    assert.deepEqual(fixed.result.promoted, ["main"]);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("a pre-existing develop branch is ignored and untouched", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    runGit(seed, ["branch", "develop"]);
    runGit(seed, ["push", "-q", "origin", "develop"]);
    runGit(local, ["fetch", "-q", "origin", "develop:develop"]);
    const localDevelopBefore = gitOutput(local, ["rev-parse", "develop"]);
    const remoteDevelopBefore = gitOutput(origin, ["rev-parse", "develop"]);
    writeFile(local, "base.txt", "base\nfeature change\n");
    const { result } = land(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.equal(gitOutput(local, ["rev-parse", "develop"]), localDevelopBefore);
    assert.equal(gitOutput(origin, ["rev-parse", "develop"]), remoteDevelopBefore);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("promotion does not create an absent intermediate branch", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    writeFile(local, "base.txt", "base\nfeature change\n");
    const { result } = land(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.notEqual(tryGit(local, ["rev-parse", "-q", "--verify", "refs/heads/develop"]), 0);
    assert.notEqual(tryGit(origin, ["rev-parse", "-q", "--verify", "refs/heads/develop"]), 0);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("land refuses a forbidden branch before committing under policy and fallback guards", () => {
  const policyRoot = makePolicyRoot("personal", {
    profile: "personal",
    commitBranches: { forbid: ["main"], onForbidden: "create-feature-branch" },
    mainline: "main",
  });
  const fallbackRoot = fs.mkdtempSync(path.join(os.tmpdir(), "commit-skill-no-policy-"));
  for (const root of [policyRoot, fallbackRoot]) {
    const repo = makeRepo();
    try {
      commitFile(repo, "base.txt", "base\n", "init");
      const mainBefore = gitOutput(repo, ["rev-parse", "main"]);
      writeFile(repo, "base.txt", "base\nmain change\n");
      const { code, result } = land(repo, ["--promote"],
        VALID_MESSAGE,
        { CLAUDE_COMMIT_POLICY_ROOT: root },
      );

      assert.equal(result.outcome, "BRANCH_FORBIDDEN");
      assert.equal(code, 28);
      assert.equal(result.branch, "main");
      assert.equal(gitOutput(repo, ["rev-parse", "main"]), mainBefore);
      assert.match(gitOutput(repo, ["status", "--short"]), /base\.txt/);
    } finally {
      cleanup(repo);
    }
  }
  cleanup(policyRoot, fallbackRoot);
});

test("committing on a resolved mainline outside the forbid list is BRANCH_FORBIDDEN", () => {
  const origin = makeBareOrigin();
  const seed = makeRepo("trunk");
  const policyRoot = makePolicyRoot("personal", {
    profile: "personal",
    commitBranches: { forbid: ["main", "master"], onForbidden: "create-feature-branch" },
    mainline: "auto",
  });
  try {
    commitFile(seed, "base.txt", "base\n", "init");
    runGit(seed, ["remote", "add", "origin", origin]);
    runGit(seed, ["push", "-q", "-u", "origin", "trunk"]);
    runGit(origin, ["symbolic-ref", "HEAD", "refs/heads/trunk"]);
    const local = cloneRepo(origin);
    try {
      const headBefore = gitOutput(local, ["rev-parse", "HEAD"]);
      writeFile(local, "base.txt", "base\ntrunk change\n");

      const preflightResult = runSkillScript(
        "preflight.ts",
        local,
        [],
        "",
        { CLAUDE_COMMIT_POLICY_ROOT: policyRoot },
      );
      const { code, result } = land(local, ["--no-push"],
        VALID_MESSAGE,
        { CLAUDE_COMMIT_POLICY_ROOT: policyRoot },
      );

      assert.equal(preflightResult.result.branchAllowed, false);
      assert.equal(result.outcome, "BRANCH_FORBIDDEN");
      assert.equal(code, 28);
      assert.equal(result.branch, "trunk");
      assert.equal(gitOutput(local, ["rev-parse", "HEAD"]), headBefore);
      assert.match(gitOutput(local, ["status", "--short"]), /base\.txt/);
    } finally {
      cleanup(local);
    }
  } finally {
    cleanup(origin, seed, policyRoot);
  }
});

test("a repository whose only branch is the feature branch founds its mainline at the landed commit", () => {
  const origin = makeBareOrigin();
  const repo = makeRepo();
  try {
    runGit(repo, ["config", "init.defaultBranch", "trunk"]);
    commitFile(repo, "base.txt", "base\n", "init");
    runGit(repo, ["branch", "-m", "feature"]);
    runGit(repo, ["remote", "add", "origin", origin]);
    runGit(repo, ["push", "-q", "-u", "origin", "feature"]);
    writeFile(repo, "base.txt", "base\nfeature change\n");
    const { result } = land(repo, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["trunk"]);
    assert.equal(gitOutput(origin, ["rev-parse", "trunk"]), result.commit);
    assert.match((result.warnings as string[]).join("\n"), /founded trunk/);
  } finally {
    cleanup(origin, repo);
  }
});

test("a mainline founded locally under --no-push is pushed by the next promotion", () => {
  const origin = makeBareOrigin();
  const repo = makeRepo("feature");
  try {
    commitFile(repo, "base.txt", "base\n", "init");
    runGit(repo, ["remote", "add", "origin", origin]);
    writeFile(repo, "base.txt", "base\nfirst\n");
    const firstLanding = land(repo, ["--promote", "--no-push"], VALID_MESSAGE).result;
    writeFile(repo, "base.txt", "base\nfirst\nsecond\n");
    const secondLanding = land(repo, ["--promote"], VALID_MESSAGE).result;

    assert.deepEqual(firstLanding.promoted, ["main"]);
    assert.equal(secondLanding.outcome, "COMMITTED");
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), secondLanding.commit);
  } finally {
    cleanup(origin, repo);
  }
});

test("an unfetched origin holding its own mainline is never founded over", () => {
  const { origin, seed, local } = seedOrigin();
  const repo = makeRepo("feature");
  try {
    runGit(repo, ["config", "init.defaultBranch", "trunk"]);
    commitFile(repo, "base.txt", "base\n", "init");
    runGit(repo, ["remote", "add", "origin", origin]);
    writeFile(repo, "base.txt", "base\nfeature change\n");
    const { result } = land(repo, ["--promote"], VALID_MESSAGE);

    assert.deepEqual(result.promoted, []);
    assert.match((result.warnings as string[]).join("\n"), /promotion skipped: no mainline/);
    assert.doesNotMatch(gitOutput(origin, ["branch", "--format=%(refname:short)"]), /trunk/);
  } finally {
    cleanup(origin, seed, local, repo);
  }
});

test("a master-only repository promotes directly to master", () => {
  const repo = makeRepo();
  try {
    runGit(repo, ["symbolic-ref", "HEAD", "refs/heads/master"]);
    commitFile(repo, "base.txt", "base\n");
    runGit(repo, ["checkout", "-q", "-b", "feature"]);
    writeFile(repo, "base.txt", "base\nfeature change\n");
    const { result } = land(repo, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["master"]);
    assert.equal(gitOutput(repo, ["rev-parse", "master"]), result.commit);
  } finally {
    cleanup(repo);
  }
});

test("promotion honors a literal policy mainline", () => {
  const { origin, seed, local } = seedOrigin();
  const policyRoot = makePolicyRoot("personal", {
    profile: "personal",
    commitBranches: { forbid: ["main"], onForbidden: "create-feature-branch" },
    mainline: "trunk",
  });
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    runGit(seed, ["branch", "trunk"]);
    runGit(seed, ["push", "-q", "origin", "trunk"]);
    runGit(local, ["fetch", "-q", "origin", "trunk:trunk"]);
    const mainBefore = gitOutput(origin, ["rev-parse", "main"]);
    writeFile(local, "base.txt", "base\nfeature change\n");
    const { result } = land(local, ["--promote"],
      VALID_MESSAGE,
      { CLAUDE_COMMIT_POLICY_ROOT: policyRoot },
    );

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["trunk"]);
    assert.equal(gitOutput(origin, ["rev-parse", "trunk"]), result.commit);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBefore);
  } finally {
    cleanup(origin, seed, local, policyRoot);
  }
});

test("a repository without origin promotes locally and warns", () => {
  const repo = makeRepo();
  try {
    commitFile(repo, "base.txt", "base\n");
    runGit(repo, ["checkout", "-q", "-b", "feature"]);
    writeFile(repo, "base.txt", "base\nfeature change\n");
    const { result } = land(repo, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(result.branchPushed, false);
    assert.equal(gitOutput(repo, ["rev-parse", "main"]), result.commit);
    assert.match((result.warnings as string[]).join("\n"), /updated locally only/);
  } finally {
    cleanup(repo);
  }
});

test("a behind mainline is fast-forwarded from origin before the feature rebase", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "remote.txt", "remote advance\n", "remote advance");
    runGit(seed, ["push", "-q", "origin", "main"]);
    const remoteAdvance = gitOutput(origin, ["rev-parse", "main"]);
    writeFile(local, "base.txt", "base\nfeature change\n");
    const { result } = land(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.equal(gitOutput(local, ["rev-parse", "main^"]), remoteAdvance);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), result.commit);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("a landed commit rebased onto a mainline that changed its neighbouring lines still promotes", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "notes.txt", "a\nb\nc\nd\ne\nf\n", "add notes");
    runGit(seed, ["push", "-q", "origin", "main"]);
    runGit(local, ["fetch", "-q", "origin"]);
    runGit(local, ["rebase", "-q", "origin/main"]);
    writeFile(local, "notes.txt", "a\nb\nc\nd\ne\nf\ng\n");
    assert.equal(land(local, [], VALID_MESSAGE).result.outcome, "COMMITTED");

    commitFile(seed, "notes.txt", "a\nb\nc\nD\ne\nf\n", "neighbouring edit");
    runGit(seed, ["push", "-q", "origin", "main"]);
    runGit(local, ["fetch", "-q", "origin"]);
    runGit(local, ["rebase", "-q", "origin/main"]);
    const { result } = landUnstamped(local, ["--promote"], "");

    assert.equal(result.outcome, "NOTHING_TO_COMMIT");
    assert.deepEqual(result.promoted, ["main"]);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("a remote-only mainline is materialized as a local tracking branch before promotion", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    runGit(local, ["branch", "-D", "main"]);
    assert.notEqual(tryGit(local, ["rev-parse", "-q", "--verify", "refs/heads/main"]), 0);
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(gitOutput(local, ["rev-parse", "main"]), result.commit);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), result.commit);
    assert.equal(
      gitOutput(local, ["for-each-ref", "--format=%(upstream:short)", "refs/heads/main"]),
      "origin/main",
    );
  } finally {
    cleanup(origin, seed, local);
  }
});

test("a failed mainline fetch returns MAINLINE_UNVERIFIED and never creates origin mainline", () => {
  const origin = makeBareOrigin();
  const repo = makeRepo();
  try {
    commitFile(repo, "base.txt", "base\n", "init");
    const localMainBefore = gitOutput(repo, ["rev-parse", "main"]);
    runGit(repo, ["checkout", "-q", "-b", "feature"]);
    runGit(repo, ["remote", "add", "origin", origin]);
    runGit(repo, ["push", "-q", "-u", "origin", "feature"]);
    runGit(repo, ["push", "-q", "origin", "main:unrelated"]);
    writeFile(repo, "base.txt", "base\nfeature change\n");

    const { code, result } = land(repo, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "MAINLINE_UNVERIFIED");
    assert.equal(code, 29);
    assert.equal(result.mainline, "main");
    assert.equal(result.branchPushed, true);
    assert.equal(gitOutput(repo, ["rev-parse", "main"]), localMainBefore);
    assert.notEqual(tryGit(origin, ["rev-parse", "-q", "--verify", "refs/heads/main"]), 0);
    assert.equal(gitOutput(origin, ["rev-parse", "feature"]), result.commit);
    assert.match((result.warnings as string[]).join("\n"), /could not verify origin\/main/);
  } finally {
    cleanup(origin, repo);
  }
});

test("an ahead or diverged mainline moves its local-only commits to a rescue branch and promotes", () => {
  for (const hasRemoteAdvance of [false, true]) {
    const { origin, seed, local } = seedOrigin();
    try {
      runGit(local, ["checkout", "-q", "main"]);
      commitFile(local, "local-only.txt", "local only\n", "local only");
      const localOnlyCommit = gitOutput(local, ["rev-parse", "main"]);
      runGit(local, ["checkout", "-q", "feature"]);
      if (hasRemoteAdvance) {
        runGit(seed, ["checkout", "-q", "main"]);
        commitFile(seed, "remote-only.txt", "remote only\n", "remote only");
        runGit(seed, ["push", "-q", "origin", "main"]);
      }
      const originMainBefore = gitOutput(origin, ["rev-parse", "main"]);
      writeFile(local, "base.txt", "base\nfeature change\n");
      const { result } = land(local, ["--promote"], VALID_MESSAGE);

      assert.equal(result.outcome, "COMMITTED");
      assert.deepEqual(result.promoted, ["main"]);
      assert.equal(gitOutput(origin, ["rev-parse", "main^"]), originMainBefore);
      const rescueBranch = /kept them on (rescue\/main-\S+)/.exec((result.warnings as string[]).join("\n"))?.[1] ?? "";
      assert.equal(gitOutput(local, ["rev-parse", rescueBranch]), localOnlyCommit);
    } finally {
      cleanup(origin, seed, local);
    }
  }
});

test("local mainline stays at origin's tip until the mainline push lands, so a concurrent landing never rescues it", () => {
  const { origin, seed, local } = seedOrigin();
  const recordDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "landing-push-first-"));
  const localMainAtPushPath = path.join(recordDirectory, "local-main-at-push");
  try {
    const originMainBefore = gitOutput(origin, ["rev-parse", "main"]);
    writeOriginHook(origin, "update", [
      "#!/bin/sh",
      'if [ "$1" != "refs/heads/main" ]; then exit 0; fi',
      `env -u GIT_DIR -u GIT_QUARANTINE_PATH -u GIT_OBJECT_DIRECTORY -u GIT_ALTERNATE_OBJECT_DIRECTORIES git -C '${local}' rev-parse refs/heads/main > '${localMainAtPushPath}'`,
      "exit 0",
      "",
    ].join("\n"));
    writeFile(local, "base.txt", "base\nfeature change\n");
    const { result } = land(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(fs.readFileSync(localMainAtPushPath, "utf8").trim(), originMainBefore);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), result.commit);
    assert.equal(gitOutput(local, ["rev-parse", "main"]), result.commit);
    assert.equal(gitOutput(local, ["branch", "--list", "rescue/*"]), "");
  } finally {
    cleanup(origin, seed, local, recordDirectory);
  }
});

test("a rejected mainline push is PROMOTE_FAILED and pushes the feature branch", () => {
  const featureBranch = "glimmervoid/session/promotion-fallback";
  const { origin, seed, local } = seedOrigin(featureBranch);
  try {
    const originMainBefore = gitOutput(origin, ["rev-parse", "main"]);
    writeOriginHook(origin, "update", rejectUpdateHook("main"));
    writeFile(local, "base.txt", "base\nfeature change\n");
    const { code, result } = land(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "PROMOTE_FAILED");
    assert.equal(code, 24);
    assert.equal(result.branchPushed, true);
    assert.deepEqual(result.promoted, []);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), originMainBefore);
    assert.equal(gitOutput(origin, ["rev-parse", featureBranch]), result.commit);
    assert.equal(gitOutput(local, ["rev-parse", "main"]), originMainBefore);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("a feature rebase conflict aborts and restores a clean feature branch", () => {
  const repo = makeRepo();
  try {
    commitFile(repo, "shared.txt", "one\ntwo\nthree\n");
    runGit(repo, ["checkout", "-q", "-b", "feature"]);
    runGit(repo, ["checkout", "-q", "main"]);
    writeFile(repo, "shared.txt", "one\nMAIN\nthree\n");
    runGit(repo, ["commit", "-q", "-am", "main change"]);
    const mainBefore = gitOutput(repo, ["rev-parse", "main"]);
    runGit(repo, ["checkout", "-q", "feature"]);
    writeFile(repo, "shared.txt", "one\nFEATURE\nthree\n");
    const { code, result } = land(repo, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "PROMOTE_CONFLICT");
    assert.equal(code, 23);
    assert.deepEqual(result.conflicts, ["shared.txt"]);
    assert.equal(gitOutput(repo, ["rev-parse", "main"]), mainBefore);
    assert.equal(gitOutput(repo, ["rev-parse", "--abbrev-ref", "HEAD"]), "feature");
    assert.equal(gitOutput(repo, ["status", "--short"]), "");
  } finally {
    cleanup(repo);
  }
});

test("a promotion whose only conflict is Unreleased changelog bullets, one side rewording a shared bullet, keeps both sides' changes and promotes", () => {
  const { origin, seed, local } = seedOrigin();
  const changelog = (bullets: string) => `# Changelog\n\n## [Unreleased]\n\n### Added\n\n${bullets}\n## [1.0.0]\n\n- First\n`;
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "CHANGELOG.md", changelog(""), "changelog");
    runGit(seed, ["push", "-q", "origin", "main"]);
    runGit(local, ["fetch", "-q", "origin"]);
    runGit(local, ["rebase", "-q", "origin/main"]);
    commitFile(seed, "CHANGELOG.md", changelog("- Shared fix\n"), "shared fix");
    runGit(seed, ["push", "-q", "origin", "main"]);
    runGit(local, ["fetch", "-q", "origin"]);
    runGit(local, ["rebase", "-q", "origin/main"]);
    commitFile(seed, "CHANGELOG.md", changelog("- Shared fix\n- Main bullet\n"), "main bullet");
    runGit(seed, ["push", "-q", "origin", "main"]);
    writeFile(local, "CHANGELOG.md", changelog("- Shared fix, reworded\n- Feature bullet\n  continued\n"));

    const { result } = land(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["main"]);
    assert.ok(result.warnings.some((warning: string) => warning.includes("kept both sides' Unreleased bullets in CHANGELOG.md")));
    assert.equal(
      gitOutput(local, ["show", "origin/main:CHANGELOG.md"]),
      changelog("- Main bullet\n- Shared fix, reworded\n- Feature bullet\n  continued\n").trimEnd(),
    );
  } finally {
    cleanup(origin, seed, local);
  }
});

test("a promotion conflicting in code and changelog reports only the code, and resolve-changelog.ts merges the changelog in the agent's own rebase", () => {
  const { origin, seed, local } = seedOrigin();
  const changelog = (bullets: string) => `# Changelog\n\n## [Unreleased]\n\n### Added\n\n${bullets}\n## [1.0.0]\n\n- First\n`;
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "CHANGELOG.md", changelog(""), "changelog");
    commitFile(seed, "code.txt", "base\n", "code");
    runGit(seed, ["push", "-q", "origin", "main"]);
    runGit(local, ["fetch", "-q", "origin"]);
    runGit(local, ["rebase", "-q", "origin/main"]);
    commitFile(seed, "code.txt", "main\n", "main code");
    commitFile(seed, "CHANGELOG.md", changelog("- Main bullet\n"), "main bullet");
    runGit(seed, ["push", "-q", "origin", "main"]);
    writeFile(local, "code.txt", "feature\n");
    writeFile(local, "CHANGELOG.md", changelog("- Feature bullet\n"));

    const { result } = land(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "PROMOTE_CONFLICT");
    assert.deepEqual(result.conflicts, ["code.txt"]);
    assert.ok(!result.warnings.some((warning: string) => warning.includes("kept both sides' Unreleased bullets")));

    runGit(local, ["fetch", "-q", "origin"]);
    assert.notEqual(spawnSync("git", ["rebase", "-q", "origin/main"], { cwd: local }).status, 0);
    fs.mkdirSync(path.join(local, "packages"));
    fs.writeFileSync(path.join(local, "packages", "CHANGELOG.md"), "untracked nested changelog\n");
    const resolveRun = spawnSync("node", [path.join(SKILL_DIR, "resolve-changelog.ts")], { cwd: path.join(local, "packages"), encoding: "utf8" });
    assert.deepEqual(JSON.parse(resolveRun.stdout), { resolvedPaths: ["CHANGELOG.md"], remainingConflicts: ["code.txt"] });
    assert.equal(gitOutput(local, ["show", ":CHANGELOG.md"]), changelog("- Main bullet\n- Feature bullet\n").trimEnd());
  } finally {
    spawnSync("git", ["rebase", "--abort"], { cwd: local });
    cleanup(origin, seed, local);
  }
});

test("a promotion conflict records the parked feature branch", () => {
  const { origin, seed, local } = seedOrigin();
  const { ledgerDirectory, ledgerPath } = makeLedgerPath();
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "base.txt", "base\nmain change\n", "main change");
    runGit(seed, ["push", "-q", "origin", "main"]);
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote"], VALID_MESSAGE, {
      CLAUDE_COMMIT_LEDGER: ledgerPath,
    });
    const [entry] = parseLedger(fs.readFileSync(ledgerPath, "utf8")).entries;

    assert.equal(result.outcome, "PROMOTE_CONFLICT");
    assert.equal(entry?.branch, "feature");
    assert.equal(entry?.commit, result.commit);
    assert.equal(entry?.outcome, "PROMOTE_CONFLICT");
    assert.deepEqual(entry?.conflicts, ["base.txt"]);
  } finally {
    cleanup(origin, seed, local, ledgerDirectory);
  }
});

test("a clean tree promotion conflict still records the parked feature branch", () => {
  const { origin, seed, local } = seedOrigin();
  const { ledgerDirectory, ledgerPath } = makeLedgerPath();
  try {
    commitFile(local, "base.txt", "base\nfeature change\n", "feature change");
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "base.txt", "base\nmain change\n", "main change");
    runGit(seed, ["push", "-q", "origin", "main"]);

    const { result } = land(local, ["--promote"], VALID_MESSAGE, {
      CLAUDE_COMMIT_LEDGER: ledgerPath,
    });
    const [entry] = parseLedger(fs.readFileSync(ledgerPath, "utf8")).entries;

    assert.equal(result.outcome, "PROMOTE_CONFLICT");
    assert.equal(entry?.branch, "feature");
    assert.equal(entry?.commit, gitOutput(local, ["rev-parse", "HEAD"]));
  } finally {
    cleanup(origin, seed, local, ledgerDirectory);
  }
});

test("--no-push records a parked branch with pushed false", () => {
  const { origin, seed, local } = seedOrigin();
  const { ledgerDirectory, ledgerPath } = makeLedgerPath();
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "base.txt", "base\nremote change\n", "remote change");
    runGit(seed, ["push", "-q", "origin", "main"]);
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote", "--no-push"], VALID_MESSAGE, {
      CLAUDE_COMMIT_LEDGER: ledgerPath,
    });
    const [entry] = parseLedger(fs.readFileSync(ledgerPath, "utf8")).entries;

    assert.equal(result.outcome, "PROMOTE_CONFLICT");
    assert.equal(entry?.pushed, false);
  } finally {
    cleanup(origin, seed, local, ledgerDirectory);
  }
});

test("an unwritable ledger keeps the promotion outcome and adds a warning", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "base.txt", "base\nremote change\n", "remote change");
    runGit(seed, ["push", "-q", "origin", "main"]);
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote", "--no-push"], VALID_MESSAGE, {
      CLAUDE_COMMIT_LEDGER: os.tmpdir(),
    });

    assert.equal(result.outcome, "PROMOTE_CONFLICT");
    assert.match((result.warnings as string[]).join("\n"), /could not record parked branch/);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("a mainline checked out in a clean worktree is fast-forwarded there", () => {
  const { origin, seed, local } = seedOrigin();
  const holder = cloneRepo(origin);
  const session = path.join(path.dirname(holder), "session");
  try {
    runGit(holder, ["worktree", "add", "-b", "feature", session, "origin/feature"]);
    writeFile(session, "base.txt", "base\nfeature change\n");
    const { result } = land(session, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.equal(gitOutput(holder, ["rev-parse", "main"]), result.commit);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), result.commit);
    assert.match((result.warnings as string[]).join("\n"), /fast-forwarded in its holding worktree/);
  } finally {
    cleanup(origin, seed, local, path.dirname(holder));
  }
});

test("a failed mainline push resets the holding worktree's main so a rerun with no message promotes", () => {
  const { origin, seed, local } = seedOrigin();
  const holder = cloneRepo(origin);
  const session = path.join(path.dirname(holder), "session");
  try {
    const originMainBefore = gitOutput(origin, ["rev-parse", "main"]);
    runGit(holder, ["worktree", "add", "-b", "feature", session, "origin/feature"]);
    writeOriginHook(origin, "update", rejectUpdateHook("main"));
    writeFile(session, "base.txt", "base\nfeature change\n");
    const failedLanding = land(session, ["--promote"], VALID_MESSAGE);

    assert.equal(failedLanding.result.outcome, "PROMOTE_FAILED");
    assert.equal(gitOutput(holder, ["rev-parse", "main"]), originMainBefore);

    fs.rmSync(path.join(origin, "hooks", "update"));
    const rerun = land(session, ["--promote"], "");

    assert.equal(rerun.result.outcome, "NOTHING_TO_COMMIT");
    assert.deepEqual(rerun.result.promoted, ["main"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), failedLanding.result.commit);
    assert.equal(gitOutput(holder, ["rev-parse", "main"]), failedLanding.result.commit);
  } finally {
    cleanup(origin, seed, local, path.dirname(holder));
  }
});

for (const [readOnlyPart, hasLocalOnlyCommit] of [
  ["index", false],
  ["working tree", false],
  ["working tree", true],
] as const) {
  test(`a mainline checked out with a read-only ${readOnlyPart}${hasLocalOnlyCommit ? " holding a local-only commit" : ""} is pushed to origin without touching that checkout`, () => {
    const { origin, seed, local } = seedOrigin();
    const holder = cloneRepo(origin);
    const session = path.join(path.dirname(holder), "session");
    const readOnlyPath = readOnlyPart === "index" ? path.join(holder, ".git", "index") : holder;
    try {
      runGit(holder, ["worktree", "add", "-b", "feature", session, "origin/feature"]);
      advanceOriginMain(seed, "mainline.txt");
      writeFile(session, "base.txt", "base\nfeature change\n");
      if (hasLocalOnlyCommit) {
        commitFile(holder, "local-only.txt", "local only\n", "local only");
      }
      const mainBefore = gitOutput(holder, ["rev-parse", "main"]);
      fs.chmodSync(readOnlyPath, readOnlyPart === "index" ? 0o444 : 0o555);
      const { result } = land(session, ["--promote"], VALID_MESSAGE);

      assert.equal(result.outcome, "COMMITTED");
      assert.equal(gitOutput(origin, ["rev-parse", "main"]), result.commit);
      assert.equal(gitOutput(origin, ["rev-parse", `${result.commit}^`]), gitOutput(seed, ["rev-parse", "main"]));
      assert.equal(gitOutput(holder, ["rev-parse", "main"]), mainBefore);
      assert.equal(gitOutput(holder, ["status", "--porcelain"]), "");
      assert.equal(gitOutput(holder, ["branch", "--list", "rescue/*"]), "");
      assert.match((result.warnings as string[]).join("\n"), /checked out read-only/);
    } finally {
      fs.chmodSync(readOnlyPath, 0o755);
      cleanup(origin, seed, local, path.dirname(holder));
    }
  });
}

for (const [readOnlyPart, readOnlyMode, restoredMode] of [
  ["server", 0o555, 0o755],
  [".git/refs/heads", 0o555, 0o755],
  ["server/core.txt", 0o444, 0o644],
] as const) {
  test(`a mainline checkout writable at its top but read-only below at ${readOnlyPart} is pushed to origin without a partial merge`, () => {
    const { origin, seed, local } = seedOrigin();
    const holder = cloneRepo(origin);
    const session = path.join(path.dirname(holder), "session");
    const readOnlyPath = path.join(holder, readOnlyPart);
    try {
      advanceOriginMain(seed, "server/core.txt");
      runGit(holder, ["pull", "-q", "--ff-only"]);
      runGit(holder, ["worktree", "add", "-b", "glimmervoid/session/feature", session, "origin/main"]);
      writeFile(session, "base.txt", "base\nfeature change\n");
      writeFile(session, "server/core.txt", "mainline change\nfeature change\n");
      writeFile(session, "newdir/new.txt", "new\n");
      const mainBefore = gitOutput(holder, ["rev-parse", "main"]);
      fs.chmodSync(readOnlyPath, readOnlyMode);
      const { result } = land(
        session,
        ["--promote", "--paths", "base.txt", "server/core.txt", "newdir/new.txt"],
        VALID_MESSAGE,
      );

      assert.equal(result.outcome, "COMMITTED");
      assert.equal(gitOutput(origin, ["rev-parse", "main"]), result.commit);
      assert.equal(gitOutput(holder, ["rev-parse", "main"]), mainBefore);
      assert.equal(gitOutput(holder, ["status", "--porcelain"]), "");
      assert.match((result.warnings as string[]).join("\n"), /checked out read-only/);
    } finally {
      fs.chmodSync(readOnlyPath, restoredMode);
      cleanup(origin, seed, local, path.dirname(holder));
    }
  });
}

test("a mainline checked out read-only stops promotion under --no-push", () => {
  const { origin, seed, local } = seedOrigin();
  const holder = cloneRepo(origin);
  const session = path.join(path.dirname(holder), "session");
  try {
    runGit(holder, ["worktree", "add", "-b", "feature", session, "origin/feature"]);
    writeFile(session, "base.txt", "base\nfeature change\n");
    const localMainBefore = gitOutput(holder, ["rev-parse", "main"]);
    const originMainBefore = gitOutput(origin, ["rev-parse", "main"]);
    fs.chmodSync(path.join(holder, ".git", "index"), 0o444);
    const { result } = land(session, ["--promote", "--no-push"], VALID_MESSAGE);

    assert.equal(result.outcome, "PROMOTE_FAILED");
    assert.ok(!(result.promoted as string[]).includes("main"));
    assert.equal(gitOutput(holder, ["rev-parse", "main"]), localMainBefore);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), originMainBefore);
  } finally {
    cleanup(origin, seed, local, path.dirname(holder));
  }
});

test("a mainline checked out read-only stops promotion without an origin", () => {
  const holder = makeRepo();
  const session = `${holder}-session`;
  try {
    commitFile(holder, "base.txt", "base\n", "init");
    runGit(holder, ["worktree", "add", "-b", "feature", session, "main"]);
    writeFile(session, "base.txt", "base\nfeature change\n");
    const mainBefore = gitOutput(holder, ["rev-parse", "main"]);
    fs.chmodSync(path.join(holder, ".git", "index"), 0o444);
    const { result } = land(session, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "PROMOTE_FAILED");
    assert.ok(!(result.promoted as string[]).includes("main"));
    assert.equal(gitOutput(holder, ["rev-parse", "main"]), mainBefore);
  } finally {
    cleanup(holder, session);
  }
});

test("a mainline checked out in a dirty worktree still lands on origin and leaves the holder untouched", () => {
  const { origin, seed, local } = seedOrigin();
  const holder = cloneRepo(origin);
  const session = path.join(path.dirname(holder), "session");
  try {
    runGit(holder, ["worktree", "add", "-b", "feature", session, "origin/feature"]);
    writeFile(holder, "base.txt", "base\nholder dirty\n");
    writeFile(session, "base.txt", "base\nfeature change\n");
    const mainBefore = gitOutput(holder, ["rev-parse", "main"]);
    const { result } = land(session, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), result.commit);
    assert.equal(gitOutput(holder, ["rev-parse", "main"]), mainBefore);
    assert.match((result.warnings as string[]).join("\n"), /origin\/main holds the landing; local main was left at .*has uncommitted changes/);
  } finally {
    cleanup(origin, seed, local, path.dirname(holder));
  }
});

function advanceOriginMain(seed: string, filePath: string): void {
  runGit(seed, ["checkout", "-q", "main"]);
  commitFile(seed, filePath, "mainline change\n", "mainline moves");
  runGit(seed, ["push", "-q", "origin", "main"]);
}

test("promotion refuses a new file, a tracked edit or a move's deleted side outside the stamped paths, while a commit-only landing leaves the edit beside it, and once both are gone promotes the landed commit", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    commitFile(local, "other-ticket.txt", "committed\n", "other ticket base");
    advanceOriginMain(seed, "mainline.txt");
    const mainBeforeLanding = gitOutput(origin, ["rev-parse", "main"]);
    writeFile(local, "other-ticket.txt", "committed\nin progress\n");
    writeFile(local, "other-ticket-new.txt", "untracked\n");
    writeFile(local, "base.txt", "base\nfeature change\n");

    const refused = land(local, ["--promote", "--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(refused.result.outcome, "UNTRACKED_OUTSIDE_STAMP");
    assert.deepEqual(refused.result.files, ["other-ticket-new.txt"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);

    runGit(local, ["add", "--", "other-ticket-new.txt"]);
    const refusedStaged = land(local, ["--promote", "--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(refusedStaged.result.outcome, "UNTRACKED_OUTSIDE_STAMP");
    assert.deepEqual(refusedStaged.result.files, ["other-ticket-new.txt"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);

    runGit(local, ["rm", "-q", "--cached", "--", "other-ticket-new.txt"]);
    fs.appendFileSync(path.join(local, ".git", "info", "exclude"), "other-ticket-new.txt\n");
    const treeStateBeforeRefusal = [gitOutput(local, ["ls-files", "--stage"]), gitOutput(local, ["diff", "--binary", "HEAD"]), gitOutput(local, ["status", "--porcelain", "--ignored"])];
    const refusedEdit = land(local, ["--promote", "--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(refusedEdit.result.outcome, "EDITED_OUTSIDE_STAMP");
    assert.equal(refusedEdit.code, 36);
    assert.deepEqual(refusedEdit.result.files, ["other-ticket.txt"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);
    assert.deepEqual([gitOutput(local, ["ls-files", "--stage"]), gitOutput(local, ["diff", "--binary", "HEAD"]), gitOutput(local, ["status", "--porcelain", "--ignored"])], treeStateBeforeRefusal);

    const commitOnly = land(local, ["--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(commitOnly.result.outcome, "COMMITTED");
    assert.equal(fs.readFileSync(path.join(local, "other-ticket.txt"), "utf8"), "committed\nin progress\n");
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);

    const refusedPromotion = landUnstamped(local, ["--promote"], "");

    assert.equal(refusedPromotion.result.outcome, "EDITED_OUTSIDE_STAMP");
    assert.deepEqual(refusedPromotion.result.files, ["other-ticket.txt"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);

    writeFile(local, "other-ticket.txt", "committed\n");
    fs.renameSync(path.join(local, "other-ticket.txt"), path.join(local, "moved.txt"));
    runGit(local, ["add", "--", "moved.txt"]);
    const refusedMove = land(local, ["--promote", "--paths", "moved.txt"], VALID_MESSAGE);

    assert.equal(refusedMove.result.outcome, "EDITED_OUTSIDE_STAMP");
    assert.deepEqual(refusedMove.result.files, ["other-ticket.txt"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);

    runGit(local, ["rm", "-q", "--cached", "--", "moved.txt"]);
    fs.renameSync(path.join(local, "moved.txt"), path.join(local, "other-ticket.txt"));
    const { result } = landUnstamped(local, ["--promote"], "");

    assert.equal(result.outcome, "NOTHING_TO_COMMIT");
    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), gitOutput(local, ["rev-parse", "HEAD"]));
    assert.equal(gitOutput(origin, ["show", "main:base.txt"]), "base\nfeature change");
    assert.equal(fs.readFileSync(path.join(local, "other-ticket-new.txt"), "utf8"), "untracked\n");
    assert.equal(gitOutput(local, ["stash", "list"]), "");
  } finally {
    cleanup(origin, seed, local);
  }
});

test("promotion refuses before moving the checkout over an ignored file mainline now tracks, names it, keeps an ignored file already holding mainline's content, and once it is moved out promotes the landed commit", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    fs.appendFileSync(path.join(local, ".git", "info", "exclude"), "cache.txt\nsame.txt\n");
    writeFile(local, "cache.txt", "local ignored\n");
    writeFile(local, "same.txt", "same\n");
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "cache.txt", "mainline tracked\n", "mainline tracks cache");
    commitFile(seed, "same.txt", "same\n", "mainline tracks same");
    runGit(seed, ["push", "-q", "origin", "main"]);
    const mainBeforeLanding = gitOutput(origin, ["rev-parse", "main"]);
    writeFile(local, "base.txt", "base\nfeature change\n");

    const refused = land(local, ["--promote", "--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(refused.result.outcome, "IGNORED_FILES_IN_THE_WAY");
    assert.equal(refused.code, 37);
    assert.deepEqual(refused.result.files, [path.join(fs.realpathSync(local), "cache.txt")]);
    assert.equal(fs.readFileSync(path.join(local, "cache.txt"), "utf8"), "local ignored\n");
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);

    fs.renameSync(path.join(local, "cache.txt"), path.join(path.dirname(local), "cache.txt"));
    const { result } = landUnstamped(local, ["--promote"], "");

    assert.equal(result.outcome, "NOTHING_TO_COMMIT");
    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), gitOutput(local, ["rev-parse", "HEAD"]));
    assert.equal(fs.readFileSync(path.join(local, "same.txt"), "utf8"), "same\n");
  } finally {
    cleanup(origin, seed, local);
  }
});

test("promotion refuses before moving the checkout over an ignored file whose name is not valid UTF-8, names it in git's quoted form, and keeps its bytes", (t) => {
  const { origin, seed, local } = seedOrigin();
  try {
    const latin1Name = Buffer.from([0x63, 0x61, 0x63, 0x68, 0xe9, 0x2e, 0x74, 0x78, 0x74]);
    const localCopy = Buffer.concat([Buffer.from(`${local}/`), latin1Name]);
    try {
      fs.writeFileSync(localCopy, "local ignored\n");
    } catch (error) {
      t.skip(`this filesystem refuses a file name that is not valid UTF-8: ${error instanceof Error ? error.message : String(error)}`);
      return;
    }
    fs.appendFileSync(path.join(local, ".git", "info", "exclude"), Buffer.concat([latin1Name, Buffer.from("\n")]));
    runGit(seed, ["checkout", "-q", "main"]);
    fs.writeFileSync(Buffer.concat([Buffer.from(`${seed}/`), latin1Name]), "mainline tracked\n");
    runGit(seed, ["add", "-A"]);
    runGit(seed, ["commit", "-q", "-m", "mainline tracks a latin1 name"]);
    runGit(seed, ["push", "-q", "origin", "main"]);
    const mainBeforeLanding = gitOutput(origin, ["rev-parse", "main"]);
    writeFile(local, "base.txt", "base\nfeature change\n");

    const refused = land(local, ["--promote", "--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(refused.result.outcome, "IGNORED_FILES_IN_THE_WAY");
    assert.deepEqual(refused.result.files, [`"${fs.realpathSync(local)}/cach\\351.txt"`]);
    assert.equal(fs.readFileSync(localCopy, "utf8"), "local ignored\n");
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("promotion refuses before moving the checkout over a file in a submodule folder that the landed tip replaces with tracked files, and keeps it", () => {
  const { origin, seed, local } = seedOrigin();
  const inner = makeRepo();
  try {
    commitFile(inner, "inner.txt", "inner\n", "inner");
    const addSubmodule = spawnSync("git", ["-c", "protocol.file.allow=always", "submodule", "add", "-q", inner, "sub"], { cwd: seed, encoding: "utf8" });
    assert.equal(addSubmodule.status, 0, addSubmodule.stderr);
    runGit(seed, ["commit", "-q", "-m", "add submodule"]);
    runGit(seed, ["push", "-q", "origin", "feature"]);
    runGit(seed, ["checkout", "-q", "main"]);
    runGit(seed, ["merge", "-q", "--ff-only", "feature"]);
    runGit(seed, ["rm", "-q", "sub"]);
    runGit(seed, ["rm", "-q", "-f", ".gitmodules"]);
    commitFile(seed, "sub/data.txt", "tracked by mainline\n", "replace the submodule with a tracked folder");
    runGit(seed, ["push", "-q", "origin", "main"]);
    runGit(local, ["pull", "-q", "--ff-only"]);
    const updateSubmodule = spawnSync("git", ["-c", "protocol.file.allow=always", "submodule", "update", "-q", "--init"], { cwd: local, encoding: "utf8" });
    assert.equal(updateSubmodule.status, 0, updateSubmodule.stderr);
    fs.appendFileSync(path.join(local, ".git", "info", "exclude"), "sub/data.txt\n");
    writeFile(local, "sub/data.txt", "local ignored\n");
    const mainBeforeLanding = gitOutput(origin, ["rev-parse", "main"]);
    writeFile(local, "base.txt", "base\nfeature change\n");

    const refused = land(local, ["--promote", "--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(refused.result.outcome, "IGNORED_FILES_IN_THE_WAY");
    assert.deepEqual(refused.result.files, [path.join(fs.realpathSync(local), "sub", "data.txt")]);
    assert.equal(fs.readFileSync(path.join(local, "sub", "data.txt"), "utf8"), "local ignored\n");
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);
  } finally {
    cleanup(origin, seed, local, inner);
  }
});

test("promotion refuses before pushing when the mainline's holding worktree has an ignored folder where the landing adds a file", () => {
  const { origin, seed, local } = seedOrigin();
  const holder = cloneRepo(origin);
  const session = path.join(path.dirname(holder), "session");
  try {
    runGit(holder, ["worktree", "add", "-b", "feature", session, "origin/feature"]);
    writeFile(holder, ".gitignore", "cache\n.gitignore\n");
    writeFile(holder, "cache/kept.txt", "holder ignored\n");
    const mainBeforeLanding = gitOutput(origin, ["rev-parse", "main"]);
    writeFile(session, "cache", "landed tracked\n");

    const refused = land(session, ["--promote", "--paths", "cache"], VALID_MESSAGE);

    assert.equal(refused.result.outcome, "IGNORED_FILES_IN_THE_WAY");
    assert.deepEqual(refused.result.files, [path.join(fs.realpathSync(holder), "cache", "kept.txt")]);
    assert.equal(fs.readFileSync(path.join(holder, "cache", "kept.txt"), "utf8"), "holder ignored\n");
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBeforeLanding);
    assert.equal(gitOutput(holder, ["rev-parse", "main"]), mainBeforeLanding);

    fs.renameSync(path.join(holder, "cache"), path.join(path.dirname(holder), "cache-kept"));
    const { result } = landUnstamped(session, ["--promote"], "");

    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(gitOutput(holder, ["rev-parse", "main"]), gitOutput(origin, ["rev-parse", "main"]));
    assert.equal(fs.readFileSync(path.join(holder, "cache"), "utf8"), "landed tracked\n");
  } finally {
    cleanup(origin, seed, local, path.dirname(holder));
  }
});

const TREE_WRITING_GIT_ARGV = /\[[^\][]*?"(reset|merge|checkout|switch|read-tree|pull|rebase|restore|stash|apply|cherry-pick|am|clean|revert|rm|mv|checkout-index|worktree)"[^\]]*\]/g;

const ARGV_THAT_CANNOT_OVERWRITE_AN_IGNORED_FILE: Record<string, string> = {
  'lib/git.ts ["rebase", ref]': "runs only in the fresh detached worktree rebaseInTemporaryWorktree adds, which holds no ignored file",
  'lib/git.ts ["rebase", "--abort"]': "runs only in the fresh detached worktree rebaseInTemporaryWorktree adds",
  'land.ts ["rebase", "--continue"]': "runs only in the fresh detached worktree rebaseInTemporaryWorktree adds",
  'lib/git.ts ["worktree", "remove", "--force", worktreePath]': "removes only the temporary rebase worktree land.ts added",
  'lib/git.ts ["worktree", "add", "--detach", worktreePath, commit]': "creates a new folder from mktemp",
  'lib/git.ts ["worktree", "list", "--porcelain"]': "reads only",
  'lib/git.ts ["worktree", "prune"]': "touches only administrative files of missing worktrees",
  'lib/changelog-merge.ts ["checkout", "--conflict=zdiff3", "--", conflictPath]': "rewrites a path the index holds as conflicted, so a tracked path, never an ignored file",
};

function isIndexOnly(argv: string): boolean {
  return /^\["reset", "--soft"/.test(argv) || /^\["rm", "--cached"/.test(argv) || /^\["restore", "--staged"/.test(argv) || (/^\["read-tree"/.test(argv) && !argv.includes('"-u"'));
}

function sourceFilesOfTheSkill(directory: string): string[] {
  return fs.readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const entryPath = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      return ["test", "node_modules"].includes(entry.name) ? [] : sourceFilesOfTheSkill(entryPath);
    }
    return /\.(ts|mjs|js)$/.test(entry.name) ? [entryPath] : [];
  });
}

test("only lib/tree-move.ts runs git commands that write a checked-out tree, so every move passes its ignored-file guard", () => {
  const unguardedArgv = sourceFilesOfTheSkill(SKILL_DIR).flatMap((sourcePath) => {
    const relativePath = path.relative(SKILL_DIR, sourcePath);
    if (relativePath === path.join("lib", "tree-move.ts")) {
      return [];
    }
    return [...fs.readFileSync(sourcePath, "utf8").matchAll(TREE_WRITING_GIT_ARGV)]
      .map((match) => `${relativePath} ${match[0].replace(/\s+/g, " ").replace("[ ", "[").replace(" ]", "]")}`)
      .filter((argv) => !isIndexOnly(argv.slice(argv.indexOf(" ") + 1)) && ARGV_THAT_CANNOT_OVERWRITE_AN_IGNORED_FILE[argv] === undefined);
  });

  assert.deepEqual(unguardedArgv, []);
});

test("promotion carries a grown Coherence journal that merges cleanly with mainline's change to the same journal", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, ".coherence/journal/shared.jsonl", "one\ntwo\nthree\nfour\nfive\n", "shared base");
    runGit(seed, ["push", "-q", "origin", "main"]);
    runGit(local, ["pull", "-q", "--ff-only", "origin", "main"]);
    commitFile(seed, ".coherence/journal/shared.jsonl", "ONE\ntwo\nthree\nfour\nfive\n", "mainline edits the top");
    runGit(seed, ["push", "-q", "origin", "main"]);
    writeFile(local, ".coherence/journal/shared.jsonl", "one\ntwo\nthree\nfour\nFIVE\n");
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote", "--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), result.commit);
    assert.equal(gitOutput(local, ["rev-parse", "HEAD"]), result.commit);
    assert.equal(fs.readFileSync(path.join(local, ".coherence/journal/shared.jsonl"), "utf8"), "ONE\ntwo\nthree\nfour\nFIVE\n");
    assert.equal(gitOutput(local, ["status", "--porcelain"]), "M .coherence/journal/shared.jsonl");
    assert.equal(gitOutput(local, ["stash", "list"]), "");
  } finally {
    cleanup(origin, seed, local);
  }
});

test("promotion leaves the branch unmoved when a grown Coherence journal conflicts with mainline's change", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, ".coherence/journal/shared.jsonl", "committed\n", "shared base");
    runGit(seed, ["push", "-q", "origin", "main"]);
    runGit(local, ["pull", "-q", "--ff-only", "origin", "main"]);
    advanceOriginMain(seed, ".coherence/journal/shared.jsonl");
    writeFile(local, ".coherence/journal/shared.jsonl", "committed\nin progress\n");
    writeFile(local, "base.txt", "base\nfeature change\n");
    const featureTipBefore = gitOutput(local, ["rev-parse", "HEAD"]);

    const { result } = land(local, ["--promote", "--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(result.outcome, "PROMOTE_FAILED");
    assert.equal(gitOutput(local, ["rev-parse", "HEAD~1"]), featureTipBefore);
    assert.equal(fs.readFileSync(path.join(local, ".coherence/journal/shared.jsonl"), "utf8"), "committed\nin progress\n");
    assert.match((result.warnings as string[]).join("\n"), /shared\.jsonl/);
    assert.equal(gitOutput(local, ["stash", "list"]), "");
  } finally {
    cleanup(origin, seed, local);
  }
});

test("a refusing pre-rebase hook stops promotion without leaking a worktree", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    advanceOriginMain(seed, "mainline.txt");
    writeExecutable(path.join(local, ".git", "hooks", "pre-rebase"), "#!/bin/sh\nexit 1\n");
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote", "--paths", "base.txt"], VALID_MESSAGE);

    assert.equal(result.outcome, "PROMOTE_FAILED");
    assert.match((result.warnings as string[]).join("\n"), /pre-rebase hook refused/);
    assert.equal(fs.existsSync(path.join(local, ".git", "rebase-merge")), false);
    assert.equal(gitOutput(local, ["stash", "list"]), "");
    const registeredWorktrees = gitOutput(local, ["worktree", "list", "--porcelain"])
      .split("\n")
      .filter((line) => line.startsWith("worktree "));
    assert.equal(registeredWorktrees.length, 1);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("--promote --no-push updates local mainline without pushing any ref", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    const originMainBefore = gitOutput(origin, ["rev-parse", "main"]);
    const originFeatureBefore = gitOutput(origin, ["rev-parse", "feature"]);
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote", "--no-push"], VALID_MESSAGE);

    assert.equal(result.outcome, "COMMITTED");
    assert.equal(result.branchPushed, false);
    assert.deepEqual(result.promoted, ["main"]);
    assert.equal(gitOutput(local, ["rev-parse", "main"]), result.commit);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), originMainBefore);
    assert.equal(gitOutput(origin, ["rev-parse", "feature"]), originFeatureBefore);
    assert.match((result.warnings as string[]).join("\n"), /--no-push left main unpushed/);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("--no-push suppresses the feature safety push on a mainline refusal", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    runGit(seed, ["checkout", "-q", "main"]);
    commitFile(seed, "base.txt", "base\nremote change\n", "remote change");
    runGit(seed, ["push", "-q", "origin", "main"]);
    const originMainBefore = gitOutput(origin, ["rev-parse", "main"]);
    const originFeatureBefore = gitOutput(origin, ["rev-parse", "feature"]);
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote", "--no-push"], VALID_MESSAGE);

    assert.equal(result.outcome, "PROMOTE_CONFLICT");
    assert.equal(result.branchPushed, false);
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), originMainBefore);
    assert.equal(gitOutput(origin, ["rev-parse", "feature"]), originFeatureBefore);
  } finally {
    cleanup(origin, seed, local);
  }
});

test("a commit land.ts did not make withholds promotion, even after a branch rename", () => {
  const { origin, seed, local } = seedOrigin();
  try {
    const mainBefore = gitOutput(origin, ["rev-parse", "main"]);
    commitFile(local, "feature-only.txt", "feature advance\n", "feature advance");
    runGit(local, ["switch", "-q", "-c", "renamed-feature"]);
    const { code, result } = landUnstamped(local, ["--promote"], VALID_MESSAGE);

    assert.equal(result.outcome, "PROMOTE_WITHHELD");
    assert.equal(code, 32);
    assert.match((result.findings as string[]).join("\n"), /^UNREVIEWED [0-9a-f]{12}: not landed through land\.ts$/);
    assert.deepEqual(result.next, { action: "runGate", gate: "gating-reviews", then: "landing", commits: [(result.findings as string[])[0]!.slice(11, 23)] });
    assert.equal(gitOutput(origin, ["rev-parse", "main"]), mainBefore);

    const clear = spawnSync("node", [path.join(SKILL_DIR, "stamp.ts"), "clear"], { cwd: local, encoding: "utf8", env: { ...process.env, REVIEW_GATES_DIR: reviewGatesDirectory(local) } });
    assert.equal(clear.status, 0, clear.stderr);
    const released = landUnstamped(local, ["--promote"], "");
    assert.deepEqual(released.result.promoted, ["main"]);
  } finally {
    cleanup(origin, seed, local);
  }
});

function parkedLine(gitCommonDir: string, repo: string, branch: string): string {
  return JSON.stringify(
    parkedEntryFixture({
      at: "2026-09-01T00:00:00.000Z",
      repo,
      gitCommonDir,
      branch,
      commit: "0123456789abcdef0123456789abcdef01234567",
      conflicts: [],
    }),
  );
}

function commonDirOf(repo: string): string {
  return gitOutput(repo, ["rev-parse", "--path-format=absolute", "--git-common-dir"]);
}

test("a deferred feature push failure without a mainline records the parked branch", () => {
  const origin = makeBareOrigin();
  const local = makeRepo("feature");
  const { ledgerDirectory, ledgerPath } = makeLedgerPath();
  try {
    commitFile(local, "base.txt", "base\n", "init");
    runGit(local, ["branch", "unrelated"]);
    runGit(local, ["remote", "add", "origin", origin]);
    writeOriginHook(origin, "update", rejectUpdateHook("feature"));
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote"], VALID_MESSAGE, {
      CLAUDE_COMMIT_LEDGER: ledgerPath,
    });
    const [entry] = parseLedger(fs.readFileSync(ledgerPath, "utf8")).entries;

    assert.equal(result.outcome, "PUSH_FAILED");
    assert.match((result.warnings as string[]).join("\n"), /promotion skipped: no mainline/);
    assert.equal(entry?.branch, "feature");
    assert.equal(entry?.mainline, null);
    assert.equal(entry?.commit, result.commit);
  } finally {
    cleanup(origin, local, ledgerDirectory);
  }
});

test("a successful promotion clears the parked entry for that branch alone", () => {
  const { origin, seed, local } = seedOrigin();
  const { ledgerDirectory, ledgerPath } = makeLedgerPath();
  try {
    const gitCommonDir = commonDirOf(local);
    const otherLine = parkedLine(gitCommonDir, local, "other");
    fs.writeFileSync(
      ledgerPath,
      `${parkedLine(gitCommonDir, local, "feature")}\n${otherLine}\n`,
      "utf8",
    );
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, ["--promote"], VALID_MESSAGE, {
      CLAUDE_COMMIT_LEDGER: ledgerPath,
    });
    const entries = parseLedger(fs.readFileSync(ledgerPath, "utf8")).entries;

    assert.equal(result.outcome, "COMMITTED");
    assert.deepEqual(result.promoted, ["main"]);
    assert.deepEqual(
      entries.map((entry) => entry.branch),
      ["other"],
    );
  } finally {
    cleanup(origin, seed, local, ledgerDirectory);
  }
});

test("a successful feature push clears the parked entry for that branch", () => {
  const { origin, seed, local } = seedOrigin();
  const { ledgerDirectory, ledgerPath } = makeLedgerPath();
  try {
    fs.writeFileSync(ledgerPath, `${parkedLine(commonDirOf(local), local, "feature")}\n`, "utf8");
    writeFile(local, "base.txt", "base\nfeature change\n");

    const { result } = land(local, [], VALID_MESSAGE, { CLAUDE_COMMIT_LEDGER: ledgerPath });

    assert.equal(result.outcome, "COMMITTED");
    assert.equal(result.branchPushed, true);
    assert.deepEqual(parseLedger(fs.readFileSync(ledgerPath, "utf8")).entries, []);
  } finally {
    cleanup(origin, seed, local, ledgerDirectory);
  }
});
