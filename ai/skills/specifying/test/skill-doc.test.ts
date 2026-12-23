import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { isDeepStrictEqual } from "node:util";
import { validateGraph } from "../lib/graph.ts";
import type { DesignSpec } from "../lib/graph.ts";

test("the first JSON example in SKILL.md validates as a design graph", () => {
  const skillText = fs.readFileSync(path.resolve(import.meta.dirname, "../SKILL.md"), "utf8");
  const example = skillText.match(/^```json\s*\n([\s\S]*?)^```/m)?.[1];
  assert.ok(example, "SKILL.md must include a fenced json design graph");
  const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), "spec-doc-"));
  try {
    const spec = JSON.parse(example ?? "") as DesignSpec;
    spec.repoRoot = repoRoot;
    fs.mkdirSync(path.join(repoRoot, "src", "export"), { recursive: true });
    assert.deepEqual(validateGraph(spec), []);
  } finally {
    fs.rmSync(repoRoot, { recursive: true, force: true });
  }
});

test("each node and edge example in design.md and slice.md is part of a design graph that validates", () => {
  const slicedExample = JSON.parse(fs.readFileSync(path.resolve(import.meta.dirname, "sliced-example.json"), "utf8")) as DesignSpec;
  const validParts = [...slicedExample.nodes, ...slicedExample.edges];
  for (const subskill of ["design.md", "slice.md"]) {
    const subskillText = fs.readFileSync(path.resolve(import.meta.dirname, "../subskills", subskill), "utf8");
    const exampleLines = subskillText.match(/^\{ .* \}$/gm) ?? [];
    assert.ok(exampleLines.length > 0, `${subskill} must include an example`);
    for (const exampleLine of exampleLines) {
      const examplePart: unknown = JSON.parse(exampleLine);
      assert.ok(validParts.some((validPart) => isDeepStrictEqual(validPart, examplePart)), `${subskill}: ${exampleLine}`);
    }
  }
});
