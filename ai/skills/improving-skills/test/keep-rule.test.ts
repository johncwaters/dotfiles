import assert from "node:assert/strict";
import { test } from "node:test";
import { judgeCandidate, type CaseRuns, type Comparison, type Run } from "../lib/keep-rule.ts";

const FULL_RUNS = 9;

function runsOf(score: number, tokens: number, count = FULL_RUNS): Run[] {
  return Array.from({ length: count }, (_, index) => ({ score, tokens: tokens * (1 + (index % 3) * 0.02), seconds: 60 + (index % 3) }));
}

function versionOf(scores: number[], tokens: number, count = FULL_RUNS): CaseRuns[] {
  return scores.map((score, index) => ({ caseName: `case-${index}`, runs: runsOf(score, tokens, count) }));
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
});

test("an identical version and a tie are reverted", () => {
  assert.equal(verdictFor({ isIdentical: true, candidate: versionOf([1, 0.5, 1, 0.5], 70_000) }), "revert");
  assert.equal(verdictFor({}), "revert");
});

test("one broken case reverts a version whose average quality rose", () => {
  assert.equal(verdictFor({ candidate: versionOf([0, 1, 1, 1], 70_000), candidateBytes: 4000 }), "revert");
});

test("small losses cannot add up past the version from before the loop", () => {
  assert.equal(verdictFor({ anchor: versionOf([1, 0.9, 1, 0.9], 100_000), candidate: versionOf([1, 0.5, 1, 0.5], 70_000) }), "revert");
});
