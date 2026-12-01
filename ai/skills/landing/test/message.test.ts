import assert from "node:assert/strict";
import { test } from "node:test";
import { normalizeMessage, validateMessage, withGeneratedTrailers } from "../lib/message.ts";

const EM_DASH = String.fromCodePoint(0x2014);

const VALID = ["feat(commit): land the change", "", "Body paragraph.", "", "Confidence: high", "Scope-risk: narrow"].join(
  "\n",
);

test("a conventional message with required trailers passes", () => {
  assert.deepEqual(validateMessage(VALID), []);
});

test("a trivial message with no trailers passes", () => {
  assert.deepEqual(validateMessage("chore: bump version to 1.2.3\n\nNo logic change.\n"), []);
});

test("a header-only message passes only for chore", () => {
  assert.deepEqual(validateMessage("chore: bump version to 1.2.3"), []);
  assert.match(validateMessage("refactor(settings): x").join("\n"), /header-only message is allowed only for chore/);
  assert.match(validateMessage("refactor(settings): x\n\n   \n").join("\n"), /header-only message is allowed only for chore/);
});

test("an unknown type is rejected", () => {
  assert.match(validateMessage("wibble: do a thing")[0] ?? "", /type must be one of/);
});

test("a malformed header is rejected", () => {
  assert.match(validateMessage("did some stuff")[0] ?? "", /header must be/);
});

test("a description over 72 characters is rejected", () => {
  const errors = validateMessage(`feat: ${"x".repeat(73)}`);
  assert.ok(errors.some((error) => error.includes("72 characters or fewer")));
});

test("a trailing period in the description is rejected", () => {
  const errors = validateMessage("feat: add a thing.");
  assert.ok(errors.some((error) => error.includes("trailing period")));
});

test("a missing blank line after the header is rejected", () => {
  const errors = validateMessage("feat: add a thing\nbody with no blank line");
  assert.ok(errors.some((error) => error.includes("must be blank")));
});

test("a missing Confidence or Scope-risk is generated into the trailer block and a stated one is kept", () => {
  const proven = { isProven: true, changedFileCount: 8 };
  const partial = "feat: add a thing\n\nBody.\n\nConstraint: keep the ABI stable\nConfidence: low";
  assert.deepEqual(validateMessage(partial), []);
  assert.equal(withGeneratedTrailers(partial, proven), `${partial}\nScope-risk: moderate\n`);
  assert.equal(withGeneratedTrailers("feat: add\n\nBody.", { isProven: false, changedFileCount: 1 }), "feat: add\n\nBody.\n\nConfidence: medium\nScope-risk: narrow\n");
  assert.equal(withGeneratedTrailers("chore: bump", proven), "chore: bump\n");
});

test("an unknown trailer label is rejected", () => {
  const errors = validateMessage(
    "feat: add a thing\n\nBody.\n\nConfidence: high\nScope-risk: narrow\nReviewed-by: nobody",
  );
  assert.ok(errors.some((error) => error.includes("unknown trailer")));
});

test("an out-of-range trailer value is rejected", () => {
  const errors = validateMessage("feat: add a thing\n\nBody.\n\nConfidence: certain\nScope-risk: narrow");
  assert.ok(errors.some((error) => error.includes("Confidence must be one of")));
});

test("a body line shaped like a trailer does not become the trailer block", () => {
  const message = "feat: add a thing\n\nNote: this reads like a trailer but is prose";
  assert.deepEqual(validateMessage(message), []);
});

test("an em dash in the body is allowed", () => {
  assert.deepEqual(validateMessage(`feat: add a thing\n\nBody ${EM_DASH} more body.`), []);
});

test("an empty message is rejected", () => {
  assert.deepEqual(validateMessage("   \n"), ["message must not be empty"]);
});

test("normalizeMessage collapses trailing newlines to exactly one", () => {
  assert.equal(normalizeMessage("feat: x\r\n\r\nbody\n\n\n"), "feat: x\n\nbody\n");
});

test("a malformed line inside a trailer block is an error, not prose", () => {
  const errors = validateMessage("feat: add a thing\n\nBody.\n\nConfidence: high\nScope-risk:");
  assert.ok(errors.some((error) => error.includes("trailer line must be")));
});

test("a misspelled trailer beside a real one is still rejected", () => {
  const errors = validateMessage(
    "feat: add a thing\n\nBody.\n\nConfidence: high\nScope-risk: narrow\nConfidance: high",
  );
  assert.ok(errors.some((error) => error.includes("unknown trailer")));
});
