import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { agyStep, runHook } from "./harness.mjs";

function stopDecision(lastAssistantMessage, extraPayload = {}) {
  const hookProcess = runHook("block-unfinished-stop.mjs", { last_assistant_message: lastAssistantMessage, ...extraPayload });
  if (hookProcess.stdout === "") return { decision: "allow", reason: "" };
  return JSON.parse(hookProcess.stdout);
}

function transcriptOf(...userEntries) {
  const transcriptPath = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "carbon-unit-")), "session.jsonl");
  fs.writeFileSync(transcriptPath, userEntries.map((entry) => JSON.stringify(entry)).join("\n") + "\n");
  return transcriptPath;
}

const prompt = (text) => ({ type: "user", message: { role: "user", content: text } });
const stopFeedback = (reason) => ({ type: "user", isMeta: true, message: { role: "user", content: `Stop hook feedback:\n${reason}` } });
const ownFeedback = stopFeedback("The reply hands over `npm test`, commands you can run yourself.");

test("the hook blocks once per turn on its own feedback, not on another Stop hook's", () => {
  const reply = "Landed. Run `! npm test`.";
  const afterCommitGate = transcriptOf(prompt("ship it"), stopFeedback("This turn ends with uncommitted edits this session made and no /landing since: a.ts."));
  assert.equal(stopDecision(reply, { stop_hook_active: true, transcript_path: afterCommitGate }).decision, "block");
  const afterOwnBlock = transcriptOf(prompt("ship it"), ownFeedback);
  assert.equal(stopDecision(reply, { stop_hook_active: true, transcript_path: afterOwnBlock }).decision, "allow");
  const nextTurn = transcriptOf(prompt("ship it"), ownFeedback, prompt("and again"));
  assert.equal(stopDecision(reply, { transcript_path: nextTurn }).decision, "block");
});

test("Codex and agy replies are judged once per turn, agy's read from its transcript", () => {
  const codexStop = (extraPayload) => runHook("block-unfinished-stop.mjs", { last_assistant_message: "Run `! npm test`.", ...extraPayload }, {}, process.cwd(), ["--agent=codex"]).stdout;
  assert.equal(JSON.parse(codexStop({ transcript_path: transcriptOf(prompt("ship it"), ownFeedback) })).decision, "block");
  assert.equal(codexStop({ stop_hook_active: true }), "");
  const agyTranscript = transcriptOf(agyStep(0, "USER_INPUT", "<USER_REQUEST>\nship it\n</USER_REQUEST>"), agyStep(1, "PLANNER_RESPONSE", "Landed. Run `! npm test`."));
  const agyStop = (extraPayload) => runHook("block-unfinished-stop.mjs", { transcriptPath: agyTranscript, ...extraPayload }, {}, process.cwd(), ["--agent=agy"]).stdout;
  assert.equal(JSON.parse(agyStop({})).decision, "continue");
  const agyStopFeedback = (stepIndex, reason) => agyStep(stepIndex, "SYSTEM_MESSAGE", `<SYSTEM_MESSAGE>\nStop hook blocked termination: ${reason}\n</SYSTEM_MESSAGE>`);
  const afterCommitGate = transcriptOf(agyStep(0, "USER_INPUT", "<USER_REQUEST>\nship it\n</USER_REQUEST>"), agyStopFeedback(1, "This turn ends with uncommitted edits this session made and no /landing since: a.ts."), agyStep(2, "PLANNER_RESPONSE", "Landed. Run `! npm test`."));
  const afterOwnBlock = transcriptOf(agyStep(0, "USER_INPUT", "<USER_REQUEST>\nship it\n</USER_REQUEST>"), agyStopFeedback(1, "The reply hands over `npm test`, commands you can run yourself."), agyStep(2, "PLANNER_RESPONSE", "Landed. Run `! npm test`."));
  const agyContinuedStop = (transcriptPath) => runHook("block-unfinished-stop.mjs", { transcriptPath, continuationActive: false, executionNum: 1 }, {}, process.cwd(), ["--agent=agy"]).stdout;
  assert.equal(JSON.parse(agyContinuedStop(afterCommitGate)).decision, "continue");
  assert.equal(agyContinuedStop(afterOwnBlock), "");
});

test("a reply handing the carbon unit a command it could run itself is sent back once per turn", () => {
  const handOffs = [
    "Run the eval in your terminal:\n```bash\nnpm run eval -- --dimension tone\n```",
    "When ready, type `! npm test` and paste the output.",
    "`! ./script/bootstrap`",
    "You can run:\n```\nbash /repo/script/check.sh\n```",
    "Run this in your terminal:\n\n```bash\nnpm test\n```",
  ];
  for (const reply of handOffs) {
    const { decision, reason } = stopDecision(reply, { cwd: "/repo" });
    assert.equal(decision, "block", reply);
    assert.match(reason, /commands you can run yourself/);
  }
  assert.equal(stopDecision("`! npm test`", { agent_id: "agent-1" }).decision, "allow");
});

test("interactive hand-offs, one script file outside the repo, and commands shown as records pass", () => {
  const passingReplies = [
    "Run this in your terminal:\n```bash\ngh auth login\n```",
    "Run `! bash /home/me/scratch/setup-keys.sh` here.",
    "I ran:\n```bash\nnpm run eval -- --dimension tone\n```\nAll dimensions passed.",
    "Example:\n```bash\nnode x.mjs\n```",
    "Interactive steps ship as one script file, never a list of `!` commands.",
    "Run `! bash ~/setup-keys.sh` in your terminal.",
    "Run this in your terminal:\n```bash\ncd ~/.dotfiles\nsudo ./install.sh\n```",
    "Run this in your terminal:\n```bash\ngh auth login \\\n  --hostname github.com\n```",
    "Run `! npx wrangler login` here.",
    "This rewrites published history, so it is your call:\n\n`! git push --force origin main`",
    "Done. The hook now sends back a reply carrying a `! cmd` line or span.",
    "Run `! bash ~/scratch/setup-keys.sh --profile work` in your terminal.",
    "Run this in your terminal:\n```bash\nenv DEBIAN_FRONTEND=noninteractive sudo apt install foo\n```",
    "Run `! yarn login` here.",
  ];
  for (const reply of passingReplies) {
    assert.equal(stopDecision(reply, { cwd: "/repo" }).decision, "allow", reply);
  }
  assert.equal(stopDecision("Run `! bash ~/scratch/login-steps.sh` in your terminal.", { cwd: os.homedir() }).decision, "allow");
  const { decision, reason } = stopDecision("`! gh auth login`\n`! op signin`", { cwd: "/repo" });
  assert.equal(decision, "block");
  assert.match(reason, /one script file/);
});
