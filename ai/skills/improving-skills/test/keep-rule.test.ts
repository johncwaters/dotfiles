import assert from "node:assert/strict";
import { test } from "node:test";
import { judgeCandidate, KEEP_RULE, type CaseRuns, type Comparison, type Run } from "../lib/keep-rule.ts";
import { foldSkillStatus, MEASURED_MODEL, type AttemptRow } from "../lib/ledger.ts";

const FULL_RUNS = 9;

function runsOf(score: number, tokens: number, count = FULL_RUNS): Run[] {
  return Array.from({ length: count }, (_, index) => ({ score, tokens: tokens * (1 + (index % 3) * 0.02), seconds: 60 + (index % 3) }));
}

function versionOf(scores: number[], tokens: number, count = FULL_RUNS): CaseRuns[] {
  return scores.map((score, index) => ({ caseName: `case-${index}`, runs: runsOf(score, tokens, count) }));
}

function flakyVersionOf(weakRunCount: number, tokens: number): CaseRuns[] {
  const [flakyCase, ...steadyCases] = versionOf([1, 1, 1, 1], tokens) as [CaseRuns, ...CaseRuns[]];
  return [{ ...flakyCase, runs: flakyCase.runs.map((run, index) => ({ ...run, score: index < weakRunCount ? 0.5 : 1 })) }, ...steadyCases];
}

function verdictFor(changes: Partial<Comparison>): string {
  return judgeCandidate({
    current: versionOf([1, 0.5, 1, 0.5], 100_000), candidate: versionOf([1, 0.5, 1, 0.5], 100_000), anchor: null,
    currentBytes: 8000, candidateBytes: 8000, isIdentical: false, fullRuns: FULL_RUNS, ...changes,
  }).verdict;
}

test("a cheaper version of equal quality is kept only once every run is in", () => {
  assert.equal(verdictFor({ candidate: versionOf([1, 0.5, 1, 0.5], 70_000, 3) }), "extend");
  assert.equal(verdictFor({ candidate: versionOf([1, 0.5, 1, 0.5], 70_000) }), "keep");
  assert.equal(verdictFor({ candidateBytes: 6000 }), "keep");
  assert.equal(verdictFor({ candidateBytes: 7900 }), "revert");
});

test("an identical version and a tie are reverted", () => {
  assert.equal(verdictFor({ isIdentical: true, candidate: versionOf([1, 0.5, 1, 0.5], 70_000) }), "revert");
  assert.equal(verdictFor({}), "revert");
});

test("one broken case reverts a version whose average quality rose", () => {
  assert.equal(verdictFor({ candidate: versionOf([0, 1, 1, 1], 70_000), candidateBytes: 4000 }), "revert");
});

test("a dip of up to 0.02 is kept only when fewer tokens pay for it", () => {
  const current = flakyVersionOf(2, 100_000);
  assert.equal(verdictFor({ current, candidate: flakyVersionOf(3, 70_000) }), "keep");
  assert.equal(verdictFor({ current, candidate: flakyVersionOf(3, 100_000), candidateBytes: 4000 }), "revert");
  assert.equal(verdictFor({ current, candidate: flakyVersionOf(4, 70_000) }), "revert");
});

test("small losses cannot add up past the version from before the loop", () => {
  assert.equal(verdictFor({ anchor: flakyVersionOf(1, 100_000), current: flakyVersionOf(2, 100_000), candidate: flakyVersionOf(3, 70_000) }), "revert");
  assert.equal(verdictFor({ anchor: versionOf([1, 0.9, 1, 0.9], 100_000), candidate: versionOf([1, 0.5, 1, 0.5], 70_000) }), "revert");
});

test("a skill rests on three rejections, and is ready again once the keep rule they were judged by has changed", () => {
  const facts = { skill: "landing", treeId: "tree", failureCount: 0, markdownBytes: 1, names: ["landing"], isHeld: false };
  const rejectionsUnder = (keepRule: string | undefined): AttemptRow[] => [1, 2, 3].map((number) => ({
    kind: "attempt", at: `2026-01-0${number}`, attempt: `landing-${number}`, skill: "landing", outcome: "rejected", hypothesis: "", reason: "", model: MEASURED_MODEL, keepRule, treeId: "tree", failureCount: 0,
  }));
  assert.equal(foldSkillStatus(facts, rejectionsUnder(KEEP_RULE)).state, "resting");
  assert.equal(foldSkillStatus(facts, rejectionsUnder(undefined)).state, "ready");
});
