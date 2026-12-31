import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { protectedPaths } from "../../protected-paths.mjs";
import { agyStep, codexPatchCall, codexRolloutLines, makeRepository, plantRepoCommands, removeAll, runHook } from "./harness.mjs";

const sandboxHome = fs.mkdtempSync(path.join(os.tmpdir(), "guard-workflow-home-"));
const repository = makeRepository();
const BACKGROUND_TASKS_ENABLED = { CLAUDE_CODE_DISABLE_BACKGROUND_TASKS: "", CLAUDE_CODE_SIMPLE: "" };
const stubBinDirectory = path.join(sandboxHome, "stub-bin");
fs.mkdirSync(stubBinDirectory);
fs.writeFileSync(
  path.join(stubBinDirectory, "gh"),
  [
    "#!/usr/bin/env node",
    'if (process.env.GH_STUB_THREAD === "offline") { process.stderr.write("error connecting to api.github.com\\n"); process.exit(1); }',
    'const thread = JSON.parse(process.env.GH_STUB_THREAD ?? \'[["greptile-apps[bot]","Bot","Finding."]]\').map(([login, type, body], index) => ({ id: 99 + index, in_reply_to_id: index === 0 ? null : 99, pull_request_url: "https://api.github.com/repos/o/r/pulls/7", user: { login, type }, body }));',
    'const words = process.argv.slice(2);',
    'const named = words.find((word) => word.startsWith("users/"))?.slice("users/".length);',
    'if (named === "copilot") { process.stderr.write("gh: Not Found (HTTP 404)\\n"); process.exit(1); }',
    'const reply = named ? { login: named, type: named.endsWith("[bot]") ? "Bot" : /greptile|types/.test(named) ? "Organization" : "User" } : words.includes("graphql") ? { data: { viewer: { login: "me" }, node: { comments: { nodes: thread.map(({ user, body }) => ({ body, author: { __typename: user.type, login: user.login } })) } } } } : words.includes("user") ? { login: "me" } : words.includes("--slurp") ? [thread, []] : thread[0];',
    "process.stdout.write(JSON.stringify(reply));",
  ].join("\n"),
  { mode: 0o755 },
);
const ATTENDED = { CLAUDE_CODE_SESSION_ATTENDED: "1", HOME: sandboxHome, PATH: `${stubBinDirectory}${path.delimiter}${process.env.PATH}`, ...BACKGROUND_TASKS_ENABLED };

after(() => removeAll(sandboxHome, repository));

function prompt(text) {
  return { type: "user", message: { role: "user", content: text } };
}

function toolUse(name, input) {
  return { type: "assistant", message: { role: "assistant", content: [{ type: "tool_use", id: `tool-${name}`, name, input }] } };
}

function assistantText(text) {
  return { type: "assistant", message: { role: "assistant", content: [{ type: "text", text }] } };
}

function toolResult(text, { toolUseId = "tool-x", isError = true } = {}) {
  return { type: "user", message: { role: "user", content: [{ type: "tool_result", tool_use_id: toolUseId, is_error: isError, content: text }] } };
}

function skillRun(skillName) {
  const launchResult = { type: "user", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "tool-Skill", content: `Launching skill: ${skillName}` }] } };
  return [toolUse("Skill", { skill: skillName }), launchResult];
}

function writeTranscript(entries) {
  const transcriptPath = path.join(fs.mkdtempSync(path.join(sandboxHome, "transcript-")), "session.jsonl");
  fs.writeFileSync(transcriptPath, entries.map((entry) => JSON.stringify(entry)).join("\n") + "\n", "utf8");
  return transcriptPath;
}

function decisionFor(payload, env = ATTENDED) {
  const processResult = runHook("guard-workflow.mjs", payload, env);
  assert.equal(processResult.status, 0, processResult.stderr);
  if (processResult.stdout === "") return { decision: "allow", reason: "" };
  const { permissionDecision, permissionDecisionReason } = JSON.parse(processResult.stdout).hookSpecificOutput;
  return { decision: permissionDecision, reason: permissionDecisionReason };
}

function bashCall(command, transcriptPath, extra = {}) {
  return { tool_name: "Bash", tool_input: { command }, transcript_path: transcriptPath, ...extra };
}

function editCall(filePath, transcriptPath) {
  return { tool_name: "Edit", tool_input: { file_path: filePath, old_string: "a", new_string: "b" }, transcript_path: transcriptPath };
}

test("raw git commit and push outside /landing are denied in every command position", () => {
  const transcriptPath = writeTranscript([prompt("fix the typo")]);
  for (const command of [
    "git commit -m x",
    "git add -A && git commit -q -m wip --no-verify && git status",
    "env -u GH_TOKEN git push origin HEAD:refs/heads/someone/branch",
    "git -C /repo commit -F -",
    "cd /repo; /usr/bin/git push",
    "bash -c 'git commit -m x'",
    "GIT_EDITOR=true git commit",
    "HUSKY=0 git push",
    "GIT_DIR=.git git commit -m x",
    'sh -c "git push"',
    "git --git-dir .git commit -m x",
    "git --work-tree . push",
    "git -c alias.ci=commit ci -m x",
    `git -c "alias.ci=!git commit" ci`,
    `git -c 'alias.ci=!git commit' ci`,
    "eval 'git push origin'",
    `echo "don't" && git commit -m 'a b'`,
    "bash <<'EOF'\ngit commit -m x\nEOF",
    "cat <<EOF\n$(git push)\nEOF",
    "cat <<'EOF' | bash\ngit commit -m x\nEOF",
    "cat <<'EOF' > /tmp/s.sh && bash /tmp/s.sh\ngit commit -m x\nEOF",
    "cat <<EOF | sh\ngit push origin main\nEOF",
    `node -e 'require("child_process").execSync("git commit -m x")'`,
    `perl -e 'system("git commit -m x")'`,
    'echo "$(git commit -m x)"',
    'result="$(git add "my file" && git commit -m done)"',
    'bash -lc "cd /repo && git push"',
    'watch -n 5 "git commit -am wip"',
    'ssh box "cd repo && git push"',
  ]) {
    const { decision, reason } = decisionFor(bashCall(command, transcriptPath));
    assert.equal(decision, "deny", command);
    assert.match(reason, /\/landing/);
  }
});

test("a :robot-blue: PR post holding a number outside its links is denied, so benchmarks stay in the PR body", () => {
  const send = (message) => decisionFor({ tool_name: "mcp__claude_ai_Slack__slack_send_message", tool_input: { channel_id: "C123", message } });
  const benchmarkPost = ":robot-blue: https://github.com/PostHog/coherence/pull/219 makes the mirrors refresh read only new commits, taking a cold Stop from 28 s and 819 MB to about 3.5 s :gottagofast:";
  const denial = send(benchmarkPost);
  assert.equal(denial.decision, "deny");
  assert.match(denial.reason, /number outside its links/);
  assert.equal(send(":robot-blue: https://github.com/PostHog/coherence/pull/220 commits the hooks; 62 added lines, ready for review :eyes:").decision, "deny");
  for (const variant of [":robot-blue: https://github.com/a/b/pull/219 cuts the wait from ２８ s", ":robot-blue: https://GitHub.com/a/b/pull/219 cuts the wait from 28 s", ":robot-blue: <https://github.com/a/b/pull/219|28s-to-3s> cuts the wait"]) {
    assert.equal(send(variant).decision, "deny", variant);
  }
  const plainPost = ":robot-blue: https://github.com/PostHog/wizard/pull/1322 new users still hand-write their first flags, so this adds `wizard feature-flags` :bufo-gives-you-a-feature-flag: Would love a review. (allowlist: https://github.com/PostHog/charts/pull/16288)";
  assert.equal(send(plainPost).decision, "allow");
  assert.equal(send(":robot-blue: the nightly digest found 3 stale branches").decision, "allow");
});

test("a Slack send without the :robot-blue: opener, and a thread reply even with it, is denied unless the carbon unit dictated or approved that exact text this turn", () => {
  const draft = "https://github.com/example/repo/pull/7 adds the export button";
  const markedDraft = `:robot-blue: ${draft}`;
  const slackSendToolNames = ["mcp__claude_ai_Slack__slack_send_message", "mcp__claude_ai_Slack__slack_schedule_message", "mcp__claude_ai_Slack__slack_send_message_draft"];
  const slackCall = (toolName, message, transcriptPath, extra = {}) => ({ tool_name: toolName, tool_input: { channel_id: "C123", message }, transcript_path: transcriptPath, ...extra });
  const threadReply = (toolName, message, transcriptPath) => decisionFor({ tool_name: toolName, tool_input: { channel_id: "C123", thread_ts: "1700000000.000100", message }, transcript_path: transcriptPath });
  const freshTurn = writeTranscript([prompt("open the PR and announce it"), assistantText(`Draft:\n${draft}`)]);
  for (const toolName of slackSendToolNames) {
    const { decision, reason } = decisionFor(slackCall(toolName, draft, freshTurn));
    assert.equal(decision, "deny", toolName);
    assert.match(reason, /:robot-blue:/);
    const threadDenial = threadReply(toolName, markedDraft, freshTurn);
    assert.equal(threadDenial.decision, "deny", `${toolName} thread reply`);
    assert.match(threadDenial.reason, /inside a thread/);
  }
  const markedDraftApprovedAfterShown = writeTranscript([prompt("answer them in the thread"), assistantText(`Draft:\n${markedDraft}`), prompt("looks good, send it")]);
  assert.equal(threadReply("mcp__claude_ai_Slack__slack_send_message", markedDraft, markedDraftApprovedAfterShown).decision, "allow");
  assert.equal(threadReply("mcp__claude_ai_Slack__slack_send_message", draft, writeTranscript([prompt(`reply in the thread with exactly this: ${draft}`)])).decision, "allow");
  const declinedAfterShown = writeTranscript([prompt("draft a reply for the thread"), assistantText(`Draft:\n${markedDraft}`), prompt("no, do not send that, I will answer them myself")]);
  assert.equal(threadReply("mcp__claude_ai_Slack__slack_send_message", markedDraft, declinedAfterShown).decision, "deny");
  const wordInsidePrompt = writeTranscript([prompt("is the export button shipping Monday? yes or no, just tell me")]);
  assert.equal(threadReply("mcp__claude_ai_Slack__slack_send_message", "yes", wordInsidePrompt).decision, "deny");
  assert.equal(decisionFor(slackCall("mcp__claude_ai_Slack__slack_send_message", draft, freshTurn, { agent_id: "subagent-1" })).decision, "deny");
  assert.equal(decisionFor(slackCall("mcp__claude_ai_Slack__slack_send_message", `:robot-blue: ${draft}`, freshTurn)).decision, "allow");
  const approvedAfterShown = writeTranscript([prompt("announce it"), assistantText(`Draft:\n${draft}`), prompt("looks good, send it")]);
  assert.equal(decisionFor(slackCall("mcp__claude_ai_Slack__slack_send_message", draft, approvedAfterShown)).decision, "allow");
  const dictated = writeTranscript([prompt(`post exactly this: ${draft}`)]);
  assert.equal(decisionFor(slackCall("mcp__claude_ai_Slack__slack_send_message", draft, dictated)).decision, "allow");
  const shownTwoTurnsAgo = writeTranscript([prompt("announce it"), assistantText(draft), prompt("wait"), assistantText("ok"), prompt("go")]);
  assert.equal(decisionFor(slackCall("mcp__claude_ai_Slack__slack_send_message", draft, shownTwoTurnsAgo)).decision, "deny");
  const agySlack = runHook("guard-workflow.mjs", {
    hookEventName: "PreToolUse",
    conversationId: "agy-slack",
    transcriptPath: writeTranscript([agyStep(0, "USER_INPUT", "<USER_REQUEST>\nsend a message\n</USER_REQUEST>")]),
    toolCall: { name: "call_mcp_tool", args: { ServerName: "slack", ToolName: "slack_send_message", Arguments: { message: draft } } },
  }, {}, process.cwd(), ["--agent=agy"]);
  assert.equal(JSON.parse(agySlack.stdout).decision, "deny");

  const messageDirectory = fs.mkdtempSync(path.join(sandboxHome, "slack-message-"));
  fs.writeFileSync(path.join(messageDirectory, "unmarked.txt"), `${draft}\n`);
  fs.writeFileSync(path.join(messageDirectory, "marked.txt"), `:robot-blue: ${draft}\n`);
  const post = (fileWord) => decisionFor(bashCall(`node /checkout/team-review/cli.ts post C123 ${fileWord}`, freshTurn, { cwd: messageDirectory })).decision;
  assert.equal(post("unmarked.txt"), "deny");
  assert.equal(post(`'${messageDirectory}/unmarked.txt'`), "deny");
  assert.equal(post("marked.txt"), "allow");
  assert.equal(post("missing.txt"), "deny");
  assert.equal(post("."), "deny");
  assert.equal(decisionFor(bashCall("node /checkout/team-review/cli.ts note question marked.txt --thread 1700000000.000100", freshTurn, { cwd: messageDirectory })).decision, "allow");
  const interruptedApproval = writeTranscript([prompt("announce it"), assistantText(`Draft:\n${draft}`), prompt("[Request interrupted by user]"), prompt("go ahead, send it")]);
  assert.equal(decisionFor(slackCall("mcp__claude_ai_Slack__slack_send_message", draft, interruptedApproval)).decision, "allow");
  const runIn = (command, directory = messageDirectory) => decisionFor(bashCall(command, freshTurn, { cwd: directory })).decision;
  for (const command of [
    "node /checkout/team-review/cli.ts post C123 unmarked.txt 2> /dev/null",
    "node /checkout/team-review/cli.ts post C123 unmarked.txt > marked.txt",
    "node /checkout/team-review/cli.ts post C123 marked.txt 2>&1",
    "cp unmarked.txt marked.txt && node /checkout/team-review/cli.ts post C123 marked.txt",
    `cd /checkout/team-review && node cli.ts post C123 ${messageDirectory}/unmarked.txt`,
  ]) {
    assert.equal(runIn(command), "deny", command);
  }
  const teamReviewDirectory = fs.mkdtempSync(path.join(sandboxHome, "team-review-"));
  assert.equal(runIn(`node ./cli.ts post C123 ${messageDirectory}/unmarked.txt`, teamReviewDirectory), "deny");
  assert.equal(runIn("grep -n 'team-review/cli.ts post' unmarked.txt"), "allow");
});

test("outside /landing a plain git commit concluding an in-progress merge passes while other commits stay denied", () => {
  const transcriptPath = writeTranscript([prompt("sync with main")]);
  const mergingRepository = makeRepository();
  after(() => removeAll(mergingRepository));
  const gitOutput = (...gitArguments) => spawnSync("git", ["-C", mergingRepository, ...gitArguments], { encoding: "utf8" }).stdout.trim();
  const mergeHeadPath = path.join(mergingRepository, ".git", "MERGE_HEAD");
  const decisionIn = (command, directory = mergingRepository) => decisionFor(bashCall(command, transcriptPath, { cwd: directory })).decision;
  assert.equal(decisionIn("git commit --no-edit"), "deny");
  fs.writeFileSync(mergeHeadPath, `${gitOutput("rev-parse", "HEAD")}\n`);
  assert.equal(decisionIn("git commit --no-edit"), "deny", "a MERGE_HEAD already in HEAD concludes no merge");
  fs.writeFileSync(mergeHeadPath, `${gitOutput("commit-tree", "HEAD^{tree}", "-m", "side")}\n`);
  for (const command of ["git commit --no-edit", "git commit -q -m 'merge main'"]) {
    assert.equal(decisionIn(command), "allow", command);
  }
  assert.equal(decisionFor(bashCall("git commit --no-edit", transcriptPath, { tool_input: { command: "git commit --no-edit", cwd: mergingRepository } })).decision, "allow");
  assert.equal(decisionFor(bashCall("git commit --no-edit", transcriptPath, { cwd: mergingRepository, tool_input: { command: "git commit --no-edit", cwd: repository } })).decision, "deny");
  for (const command of [
    "git commit --no-edit --no-verify",
    "git commit -n --no-edit",
    "git commit -en --no-edit",
    "git commit -a --no-edit",
    "git commit --no-edit -- a.txt",
    "git commit --no-edit && git push",
    "git commit --no-edit; git commit --no-edit",
    "git --git-dir=.git commit --no-edit",
    'git commit -m "$(git push)"',
    "cd / && git commit -m x",
  ]) {
    assert.equal(decisionIn(command), "deny", command);
  }
});

test("outside /landing a commit into a throwaway temp or scratchpad repository and a dry-run push are allowed while a commit that may reach a real repository stays denied", () => {
  const transcriptPath = writeTranscript([prompt("try and break it")]);
  const hookTemporaryRoot = fs.mkdtempSync(path.join(os.tmpdir(), "guard-workflow-tmpdir-"));
  const sessionTemporaryRoot = fs.mkdtempSync(path.join(os.tmpdir(), "guard-workflow-session-"));
  const hookEnvironment = { ...ATTENDED, TMPDIR: hookTemporaryRoot, CLAUDE_CODE_TMPDIR: sessionTemporaryRoot };
  const scratchpadRepository = path.join(sessionTemporaryRoot, "claude-1000", "project", "session", "scratchpad", "probe");
  fs.mkdirSync(path.join(scratchpadRepository, ".git"), { recursive: true });
  after(() => removeAll(sessionTemporaryRoot));
  const temporaryRepository = fs.mkdtempSync(path.join(hookTemporaryRoot, "probe-"));
  fs.mkdirSync(path.join(temporaryRepository, ".git"));
  fs.mkdirSync(path.join(temporaryRepository, "empty"));
  const temporaryRepositoryWithCommonDirectory = fs.mkdtempSync(path.join(hookTemporaryRoot, "common-"));
  fs.mkdirSync(path.join(temporaryRepositoryWithCommonDirectory, ".git"));
  fs.writeFileSync(path.join(temporaryRepositoryWithCommonDirectory, ".git", "commondir"), `${repository}/.git\n`);
  const temporaryWorktree = fs.mkdtempSync(path.join(hookTemporaryRoot, "worktree-"));
  fs.writeFileSync(path.join(temporaryWorktree, ".git"), `gitdir: ${repository}/.git/worktrees/x\n`);
  const temporaryLinkToRepository = path.join(hookTemporaryRoot, "repo-link");
  fs.symlinkSync(repository, temporaryLinkToRepository);
  after(() => removeAll(hookTemporaryRoot));
  for (const command of [
    `git -C ${temporaryRepository} commit --allow-empty -m x`,
    `git -C ${temporaryRepository} -c user.name=a commit -q --allow-empty -m 'a b'`,
    `git -C ${scratchpadRepository} commit --allow-empty -m x`,
    "git push --dry-run origin HEAD",
    "git push -n origin main",
    "git push -n -u -v origin HEAD:main",
  ]) {
    assert.equal(decisionFor(bashCall(command, transcriptPath), hookEnvironment).decision, "allow", command);
  }
  for (const command of [
    `git -C ${repository} commit -m x`,
    "T=$(mktemp -d); git init -q $T/Repo; git -C $T/Repo commit -q --allow-empty -m x",
    'T=$(mktemp -d); git -C "${T}/Repo" commit -m x',
    `X=$(mktemp -d); printf -v $'\\x58' '%s' '/ -C ${repository}'; git -C $X commit -am y`,
    `DIRSTACK=$(mktemp -d); cd ${repository}; git -C $DIRSTACK commit --allow-empty -m x`,
    `cd ${repository}; git -C ${temporaryRepository} commit -m x`,
    `git -C ${repository} worktree add ${hookTemporaryRoot}/w && git -C ${hookTemporaryRoot}/w commit -m x`,
    `git init -q ${hookTemporaryRoot}/fresh && git -C ${hookTemporaryRoot}/fresh commit --allow-empty -m x`,
    `git -C ${hookTemporaryRoot} commit -m x`,
    `git -C ${sessionTemporaryRoot} commit -m x`,
    `git -C ${path.dirname(scratchpadRepository)} commit -m x`,
    `git -C ${repository} worktree add ${temporaryRepository}/empty && git -C ${temporaryRepository}/empty commit -m x`,
    `git -C ${temporaryRepository}/empty init --separate-git-dir ${repository}/.git && git -C ${temporaryRepository}/empty commit -m x`,
    `git -C ${temporaryRepository}/empty commit -m x`,
    `git -C ${temporaryRepositoryWithCommonDirectory} commit -m x`,
    `git -C ${repository} status && git -C ${temporaryRepository} commit -m x`,
    `git -C ${temporaryRepository} commit -m '<<EOF\n'; git push origin main; echo '\nEOF\n'`,
    `git -C ${temporaryRepository} commit -m "<<EOF\n"; git -C ${repository} commit -am y; echo "\nEOF\n"`,
    `git -C ${temporaryWorktree} commit -m x`,
    `git -C ${temporaryLinkToRepository} commit -m x`,
    `git -C ${temporaryRepository} -C ${repository} commit -m x`,
    "T=$(mktemp -d); cd $T && git commit -m x",
    "T=$(mktemp -d); git -C $T/Repo commit -m x && git commit -m y",
    "T=$(mktemp -d ./probe.XXXX); git -C $T commit -m x",
    "T=$(mktemp -d); T=.; git -C $T commit -m x",
    "T=$(mktemp -d); git -C $T --git-dir .git commit -m x",
    "T=$(mktemp -d); GIT_DIR=.git git -C $T commit -m x",
    "export TMPDIR=.; T=$(mktemp -d); git -C $T commit -m x",
    `T=$(mktemp -d); ln -s ${repository} $T/r; git -C $T/r commit -m x`,
    "T=$(mktemp -d); bash <<'EOF'\ngit -C $T commit -m x\nEOF",
    "git push --dry-run origin main && git push origin main",
    "git push --dry-run --no-dry-run origin main",
    `T=$(mktemp -d); git clone -q ${repository} $T/r; git -C $T/r push origin HEAD:main`,
    `git -C ${temporaryRepository} push origin HEAD:main`,
    'git push --dry-run origin "$(git push origin main)"',
    `git -C ${temporaryRepository} commit -m "$(git -C ${repository} commit -am y)"`,
    "T=$(mktemp -d); cd /; git -C ./$T commit -m x",
    `git -C ${path.relative(process.cwd(), temporaryRepository)} commit -m x`,
    "git push -o -n origin HEAD:main",
    "git push -n --no-dry origin HEAD:main",
    'git push --dry-run "--no-dry-run" origin HEAD:main',
    "git push --dry-run '--no-dry-run' origin HEAD:main",
    "git push --dry-run origin ${ git push origin main; }",
    "git push --dry-run origin ${| git push origin main; }",
    "FLAG=--no-dry-run; git push -n $FLAG origin HEAD:main",
    "git push -n -{n,-no-dry-run} origin HEAD:main",
    "git push -n {--no-dry-run,origin} HEAD:main",
    "git push -n --receive-pack=git push",
    "git push --dry-run --receiv=git push",
    "git push --dry-run --exec=git push",
    "git push -n --repo=origin",
    "git -C {.,commit,--allow-empty,-m} push -n",
    "git -c {a.b=c,commit,--allow-empty,-m} push -n",
    'T=". commit --allow-empty -m"; git -C $T push -n',
    `T="${temporaryRepository} -C ${repository}"; git -C $T commit -m x`,
    `T=$(mktemp -d); git init -q $T; X='$(git push origin main)'; git -C $T commit --allow-empty -m "\${X@P}"`,
    `git -C ${temporaryRepository} commit -m \${ git -C ${repository} commit -am y; }`,
    `git -C ${temporaryRepository} commit -m \${| git -C ${repository} commit -am y; }`,
    `git -C ${temporaryRepository} -c Alias.ci=commit commit -m x`,
    `T=$(mktemp -d); IFS=:; U=$T:-C:${repository}; git -C $U commit -am y`,
    `IFS=@; D=$(mktemp -d); git init -q $D; X=$D@-C@${repository}; git -C $X commit --allow-empty -m y`,
    `PWD=$(mktemp -d); cd ${repository}; git -C $PWD commit --allow-empty -m x`,
    `_=$(mktemp -d); true ${repository}; git -C $_ commit --allow-empty -m x`,
    `OLDPWD=$(mktemp -d); cd ${repository}; cd /; git -C "\${OLDPWD}" commit --allow-empty -m x`,
    "T=$(mktemp -d -t probe); git -C \"$T\" commit -m x",
  ]) {
    assert.equal(decisionFor(bashCall(command, transcriptPath), hookEnvironment).decision, "deny", command);
  }
  const missingTemporaryRoot = { ...ATTENDED, TMPDIR: path.join(hookTemporaryRoot, "gone") };
  assert.equal(decisionFor(bashCall(`git -C ${repository} commit -m x`, transcriptPath), missingTemporaryRoot).decision, "deny");
  const unsetSessionRoot = { ...hookEnvironment, CLAUDE_CODE_TMPDIR: "" };
  assert.equal(decisionFor(bashCall(`git -C ${scratchpadRepository} commit --allow-empty -m x`, transcriptPath), unsetSessionRoot).decision, "deny");
  assert.match(decisionFor(bashCall(`git -C ${repository} commit -m x`, transcriptPath), hookEnvironment).reason, /git -C <literal absolute path> commit/);
});

test("git commands that neither commit nor push are allowed", () => {
  const transcriptPath = writeTranscript([prompt("look around")]);
  for (const command of ["git status", "git log --grep commit", "git commit-tree HEAD^{tree}", "echo git commit", "git push-not-a-command"]) {
    assert.equal(decisionFor(bashCall(command, transcriptPath)).decision, "allow", command);
  }
});

test("git commit or push inside quoted search text or a literal heredoc body is allowed", () => {
  const transcriptPath = writeTranscript([prompt("look around")]);
  for (const command of [
    "grep -n 'Raw git commit; git push' hooks/guard.mjs",
    "node land.ts --promote <<'MSG'\nfix: thing\n\ngit commit and git push stay denied\nMSG",
    "cat <<EOF\ngit push is denied\nEOF",
  ]) {
    assert.equal(decisionFor(bashCall(command, transcriptPath)).decision, "allow", command);
  }
});

test("double-quoted text or a shell comment holding escaped quotes, a redirect, or git commit is neither a repo write nor a commit", () => {
  const transcriptPath = writeTranscript([prompt("look around")]);
  for (const command of [
    "gh pr view 1 # ends with <sub>Automated review</sub>",
    "ls\n# don't > notes.md",
    'echo "x \\"a>b\\" y"',
    'jq -r ".[] | select(.n > 1) | \\"\\(.a) \\(.b)\\"" a.txt',
    'pgrep -fa "git.*fetch|git-remote|git commit"',
  ]) {
    assert.equal(decisionFor(bashCall(command, transcriptPath, { cwd: repository })).decision, "allow", command);
  }
  assert.equal(decisionFor(bashCall("echo $(true)#x > notes.md", transcriptPath, { cwd: repository })).decision, "deny");
});

test("a long build, suite, install, or converge in the foreground is denied for every agent and allowed in the background", () => {
  const transcriptPath = writeTranscript([prompt("run the suite")]);
  const longCommands = [
    "bash test/run-all.sh",
    "cd /repo && ./test/run-all.sh 2>&1 | tail",
    "npm ci",
    "timeout 600 pnpm install --frozen-lockfile",
    "sudo apt-get install -y jq",
    "brew bundle --file Brewfile",
    "~/.dotfiles/script/bootstrap",
    "dot",
    "sudo apt-get -y install jq",
    "pnpm -C web install",
    "npm --prefix ui ci",
    "yarn",
    "npm it",
    "sh -c 'npm ci'",
    'bash -c "pnpm install"',
    'bash -c -- "npm install"',
    'sh -c -- "npm install"',
    'eval -- "npm install"',
    'bash -c """npm install"',
    "bash -lc 'true&&run-all.sh'",
    "bash -ec 'true&&dot'",
    "sh -xc '(dot)'",
    "ssh host 'true&&run-all.sh'",
    "docker exec c 'foo;run-all.sh'",
    "bash -c $'true&&run-all.sh'",
    '"/tmp/dir(1)/run-all.sh"',
    "'/tmp/dir(1)/run-all.sh'",
    '"/tmp/a;b/script/bootstrap"',
    "bash -x test/run-all.sh",
    "cd test && ./run-all.sh",
  ];
  for (const command of longCommands) {
    assert.equal(decisionFor(bashCall(command, transcriptPath)).decision, "deny", command);
    assert.equal(decisionFor(bashCall(command, transcriptPath, { agent_id: "agent-1" }), BACKGROUND_TASKS_ENABLED).decision, "deny", command);
    const backgroundCall = { tool_name: "Bash", tool_input: { command, run_in_background: true }, transcript_path: transcriptPath };
    assert.equal(decisionFor(backgroundCall).decision, "allow", command);
  }
  for (const command of [
    "dot status",
    "dot --help",
    "npm test -- export",
    "yarn test",
    "grep -n 'npm install' README.md",
    'grep -n "npm install" README.md',
    'grep -E "(dot|foo)" README.md',
    "grep -E '(dot|foo)' README.md",
    'rg -n "foo|dot|run-all.sh" ai/',
    "bash ai/test.sh",
    "echo dotfiles",
    "cat ~/.dotfiles/AGENTS.md",
  ]) {
    assert.equal(decisionFor(bashCall(command, transcriptPath)).decision, "allow", command);
  }
  assert.equal(decisionFor(bashCall("npm ci", transcriptPath), { ...ATTENDED, CLAUDE_CODE_DISABLE_BACKGROUND_TASKS: "1" }).decision, "allow");
});

test("a kill by a pattern that matches its own Bash call is denied", () => {
  const transcriptPath = writeTranscript([prompt("stop the server")]);
  for (const command of [
    'pkill -f "node server.js"',
    "pkill -9 -f vite",
    "sleep 1; pkill -fx vite",
    "kill $(pgrep -f vite)",
    "kill -9 `pgrep -f vite`",
    "pgrep -f vite | xargs -r kill",
    "npm run dev & sleep 1; pkill -f '[n]pm run dev'",
    "node bin/glimmervoid.ts packs preview & sleep 2; kill $(pgrep -f 'glimmervoid.ts [p]acks preview')",
    "pkill -f 'vite('",
    "pgrep -f 'vite|esbuild' | xargs kill",
    "pgrep -f vite | grep -v grep | xargs kill",
    "for pid in $(pgrep -f vite); do kill $pid; done",
    "pkill -f '\\<vite\\>'",
    'node server.js & sleep 1; pkill -f "node\\s+server"',
    "true zzqvite & sleep 1; pkill -fi '[Z]ZQVITE'",
    "true zzqvite\nsleep 1\npkill -f '[z]zqvite.*[s]leep'",
    "pkill -f $'vite'",
    "pkill -f '[s]hell-snapshots'",
  ]) {
    const { decision, reason } = decisionFor(bashCall(command, transcriptPath));
    assert.equal(decision, "deny", command);
    assert.match(reason, /its own Bash call/);
  }
  for (const command of [
    "pkill -f '[v]ite'",
    "pkill -f '[n]ode server'",
    'pkill -f "[n]ode server"',
    "pkill -f '[v]ite' 2>/dev/null",
    "pkill -f '[v]ite' > /dev/null 2>&1",
    "pkill -f '[v]ite' -u john",
    "pkill -HUP -f '[v]ite'",
    "kill $(pgrep -f '[v]ite')",
    "pgrep -f '[v]ite' | xargs kill",
    "pkill -f '[v]ite('",
    `pkill -f '(a+)+[!]'; echo ${"a".repeat(40)}`,
    "pkill vite",
    "pgrep -f vite",
  ]) {
    assert.equal(decisionFor(bashCall(command, transcriptPath)).decision, "allow", command);
  }
});

test("gh pr create is denied unless /opening-prs ran since the last carbon-unit prompt, even after /landing", () => {
  const createCommands = ['gh pr create --title "Fix" --body-file body.md', "gh -R o/r pr create --draft -b x", "\\gh pr create -b x", "cd repo && gh pr create --fill", "gh pr new --fill", "gh pr -R o/r create --fill", "gh pr --repo o/r new -b x", "gh api repos/o/r/pulls -f title=T -f head=b -f base=main"];
  const voiceAndLandingOnly = writeTranscript([prompt("ship it"), ...skillRun("writing-in-voice"), ...skillRun("landing")]);
  for (const command of createCommands) {
    const decision = decisionFor(bashCall(command, voiceAndLandingOnly));
    assert.equal(decision.decision, "deny", command);
    assert.match(decision.reason, /\/opening-prs/, command);
  }
  const openingRunThenPrompt = writeTranscript([prompt("open a PR"), ...skillRun("opening-prs"), prompt("now open another")]);
  assert.equal(decisionFor(bashCall(createCommands[0], openingRunThenPrompt)).decision, "deny");
  const openingRun = writeTranscript([prompt("open a PR"), ...skillRun("opening-prs"), ...skillRun("writing-in-voice")]);
  for (const command of createCommands) assert.equal(decisionFor(bashCall(command, openingRun)).decision, "allow", command);
  const agyOpeningRun = writeTranscript([
    agyStep(0, "USER_INPUT", "<USER_REQUEST>\n/opening-prs\n</USER_REQUEST>"),
    agyStep(1, "PLANNER_RESPONSE", "", [{ name: "view_file", args: { AbsolutePath: path.join(sandboxHome, ".claude/skills/writing-in-voice/SKILL.md") } }]),
  ]);
  const agyCreate = { toolCall: { name: "run_command", args: { CommandLine: "gh pr create --fill" } }, transcriptPath: agyOpeningRun, conversationId: "agy-1" };
  assert.equal(runHook("guard-workflow.mjs", agyCreate, { HOME: sandboxHome }, process.cwd(), ["--agent=agy"]).stdout, "");
  for (const command of ["gh pr view 7", "rg 'gh pr create' docs", "gh pr ready 7", "gh api repos/o/r/pulls", "gh api -X PATCH repos/o/r/pulls/7 -f state=closed"]) assert.equal(decisionFor(bashCall(command, voiceAndLandingOnly)).decision, "allow", command);
});

test("a /landing or /opening-prs run allows raw commits until the next carbon-unit prompt, except ones that skip the repo hooks", () => {
  const commitSkillRun = writeTranscript([prompt("ship it"), ...skillRun("landing")]);
  assert.equal(decisionFor(bashCall('git commit -m "WIP set-aside"', commitSkillRun)).decision, "allow");
  const slashRun = writeTranscript([prompt("<command-name>/landing</command-name>\n<command-message>landing</command-message>")]);
  assert.equal(decisionFor(bashCall("git push", slashRun)).decision, "allow");
  const nextPrompt = writeTranscript([prompt("ship it"), ...skillRun("landing"), prompt("now change the colour")]);
  assert.equal(decisionFor(bashCall("git commit -m x", nextPrompt)).decision, "deny");
  const openPullRequestRun = writeTranscript([prompt("open a PR"), ...skillRun("opening-prs")]);
  assert.equal(decisionFor(bashCall('git add -A && git commit -m "WIP set-aside"', openPullRequestRun)).decision, "allow");
  const rejectedRun = writeTranscript([prompt("ship it"), toolUse("Skill", { skill: "landing" }), toolResult("The tool use was rejected.", { toolUseId: "tool-Skill" })]);
  assert.equal(decisionFor(bashCall("git commit -m x", rejectedRun)).decision, "deny");
  const hookBypasses = [
    "git commit --no-verify -m x",
    "git commit -nm x",
    "git -C repo push --no-verify origin main",
    "cd repo && git commit -an -m x",
    "git commit -m \"$(cat <<'EOF'\nmsg\n\nbody\nEOF\n)\" --no-verify",
    "git commit -m x \\\n  --no-verify",
    "git commit -m \"a;b\" --no-verify",
    "git push --no-verif origin main",
    "git -c core.hooksPath=/dev/null commit -m x",
    "HUSKY=0 git commit -m x",
  ];
  for (const hookBypass of hookBypasses) {
    const { decision, reason } = decisionFor(bashCall(hookBypass, commitSkillRun));
    assert.equal(decision, "deny", hookBypass);
    assert.match(reason, /--no-verify/);
  }
  assert.equal(decisionFor(bashCall("git push -n origin main", commitSkillRun)).decision, "allow");
  assert.equal(decisionFor(bashCall("git commit -m 'skip --no-verify talk'", commitSkillRun)).decision, "allow");
  assert.equal(decisionFor(bashCall('git commit -m "feat: deny --no-verify and -n flags"', commitSkillRun)).decision, "allow");
});

test("subagents and malformed input are never gated, and unattended or transcriptless sessions are gated only on raw commits", () => {
  const transcriptPath = writeTranscript([prompt("fix it")]);
  assert.equal(decisionFor(bashCall("git push", transcriptPath, { agent_id: "agent-1" })).decision, "allow");
  const unattended = { CLAUDE_CODE_SESSION_ATTENDED: "0", HOME: sandboxHome };
  assert.equal(decisionFor(bashCall("git push", transcriptPath), unattended).decision, "deny");
  assert.equal(decisionFor(bashCall("pkill -f node", transcriptPath), unattended).decision, "allow");
  assert.equal(decisionFor(bashCall("git push", path.join(sandboxHome, "missing.jsonl")), unattended).decision, "deny");
  assert.equal(decisionFor(bashCall("ls", path.join(sandboxHome, "missing.jsonl"))).decision, "allow");
  const malformed = runHook("guard-workflow.mjs", "not json", ATTENDED);
  assert.equal(malformed.status, 0);
  assert.equal(malformed.stdout, "");
});

test("the first repo edit of a session without /specifying is denied once", () => {
  const repoFile = path.join(repository, "a.txt");
  const fresh = writeTranscript([prompt("add an export button")]);
  const { decision, reason } = decisionFor(editCall(repoFile, fresh));
  assert.equal(decision, "deny");
  const deniedEdit = [prompt("add an export button"), toolUse("Edit", { file_path: repoFile }), toolResult(`PreToolUse:Edit hook error: ${reason}`, { toolUseId: "tool-Edit" })];
  const afterDenial = writeTranscript([...deniedEdit, assistantText("The carbon unit dictated this edit verbatim, so retrying.")]);
  assert.equal(decisionFor(editCall(repoFile, afterDenial)).decision, "allow");
  const unstatedRetry = decisionFor(editCall(repoFile, writeTranscript(deniedEdit)));
  assert.equal(unstatedRetry.decision, "deny");
  assert.match(unstatedRetry.reason, /no reply naming a case/);
  const specClaimEntries = [...deniedEdit, assistantText("Let me check the log first."), toolUse("Bash", { command: "git log -1" }), assistantText("The task list entry is my spec, so this resumes from it.")];
  const specClaimRetry = decisionFor(editCall(repoFile, writeTranscript(specClaimEntries)));
  assert.equal(specClaimRetry.decision, "deny");
  assert.match(specClaimRetry.reason, /~\/\.agents\/specs/);
  const harnessReply = { type: "assistant", isApiErrorMessage: true, message: { role: "assistant", model: "<synthetic>", content: [{ type: "text", text: "API Error: the carbon unit dictated nothing" }] } };
  assert.equal(decisionFor(editCall(repoFile, writeTranscript([...deniedEdit, harnessReply]))).decision, "deny");
  const restatedAfterClaim = [...specClaimEntries, toolUse("Edit", { file_path: repoFile }), toolResult(`PreToolUse:Edit hook error: ${specClaimRetry.reason}`, { toolUseId: "tool-Edit" }), assistantText("The carbon unit said to skip /specifying for this one.")];
  assert.equal(decisionFor(editCall(repoFile, writeTranscript(restatedAfterClaim))).decision, "allow");
  assert.equal(decisionFor(editCall(repoFile, writeTranscript([...deniedEdit, assistantText("No spec needed: a typo fix.")]))).decision, "allow");
  const skipChosenInRound = [...deniedEdit, toolUse("AskUserQuestion", { questions: [] }), toolResult('Your questions have been answered: "Skip?"="Skip /specifying (Recommended)".', { toolUseId: "tool-AskUserQuestion", isError: false })];
  assert.equal(decisionFor(editCall(repoFile, writeTranscript(skipChosenInRound))).decision, "allow");
  const shortSkipChosen = [...deniedEdit, toolUse("AskUserQuestion", { questions: [] }), toolResult('Your questions have been answered: "Spec?"="Skip spec, ship it".', { toolUseId: "tool-AskUserQuestion", isError: false })];
  assert.equal(decisionFor(editCall(repoFile, writeTranscript(shortSkipChosen))).decision, "allow");
  const negatedSkipChosen = [...deniedEdit, toolUse("AskUserQuestion", { questions: [] }), toolResult('Your questions have been answered: "Spec?"="No, don\'t skip spec: run /specifying".', { toolUseId: "tool-AskUserQuestion", isError: false })];
  assert.equal(decisionFor(editCall(repoFile, writeTranscript(negatedSkipChosen))).decision, "deny");
  const caseSentBesideDeniedRetry = [...deniedEdit, assistantText("No spec needed: a typo fix."), toolUse("Edit", { file_path: repoFile }), toolResult(`PreToolUse:Edit hook error: ${unstatedRetry.reason}`, { toolUseId: "tool-Edit" })];
  assert.equal(decisionFor(editCall(repoFile, writeTranscript(caseSentBesideDeniedRetry))).decision, "allow");
  const specifyChosenInRound = [...deniedEdit, toolUse("AskUserQuestion", { questions: [] }), toolResult('Your questions have been answered: "Is this a typo fix, or should I skip /specifying?"="Run /specifying".', { toolUseId: "tool-AskUserQuestion", isError: false })];
  assert.equal(decisionFor(editCall(repoFile, writeTranscript(specifyChosenInRound))).decision, "deny");
  const hookSource = fs.readFileSync(path.resolve(import.meta.dirname, "../guard-workflow.mjs"), "utf8");
  const afterReadingSource = writeTranscript([prompt("add an export button"), toolUse("Read", { file_path: "guard-workflow.mjs" }), toolResult(hookSource, { toolUseId: "tool-Read", isError: false })]);
  assert.equal(decisionFor(editCall(repoFile, afterReadingSource)).decision, "deny");
  const outsideRepository = path.join(sandboxHome, "elsewhere");
  const homeRepository = path.join(sandboxHome, "home-repo");
  fs.cpSync(repository, homeRepository, { recursive: true });
  for (const [command, cwd] of [
    ["sed -i 's/one/two/' a.txt", repository],
    ["perl -pi -e 's/one/two/' a.txt", repository],
    ["cat > a.txt <<'EOF'\nfrom > to\nEOF", repository],
    ["echo two >> a.txt", repository],
    ["echo two | tee -a a.txt", repository],
    [`cd ${repository} && sed -i s/one/two/ a.txt`, outsideRepository],
    ["printf two > \"$TARGET\"", repository],
    ["grep -l one -r . | xargs sed -i 's/one/two/'", repository],
    ["find . -name '*.txt' -exec sed -i 's/one/two/' {} +", repository],
    ["git -C . apply x.patch", repository],
    ["sed -i 's/\"/x/' a.txt; echo \"z\"", repository],
    ["sed -i --expression=s/one/two/ a.txt", repository],
    ["sed -i '' 's/one/two/' a.txt", repository],
    ["sed -i 's/one/two/;s/three/four/' a.txt", repository],
    [`sed -i 's/one/two/;s/three/four/' ${path.join(sandboxHome, "scratch.txt")} a.txt 2>/dev/null`, repository],
    [`sed -i 's/one two/three/' a.txt ${path.join(sandboxHome, "scratch.txt")}`, repository],
    [`cd ${outsideRepository} && sed -i 's/one two/three/' ${path.join(repository, "a.txt")}`, repository],
    [`cd ${outsideRepository} && sed -n -i '' ${path.join(repository, "a.txt")}`, repository],
    ["perl -0pi -e 's/one/two/' a.txt", repository],
    [`(cd ${repository} && sed -i s/one/two/ a.txt)`, outsideRepository],
    [`cd ${repository}\nsed -i s/one/two/ a.txt`, outsideRepository],
    ["bash -c \"sed -i s/one/two/ a.txt\"", repository],
    ["bash -c 'sed -i s/one/two/ a.txt'", repository],
    [`S=${repository}; cat > $S/a.txt <<'EOF'\ntwo\nEOF`, outsideRepository],
    [`cat > $S/a.txt; S=${sandboxHome}`, repository],
    [`S=${sandboxHome}; declare S=${repository}; echo x > $S/a.txt`, repository],
    [`S=${repository}; (S=${sandboxHome}); echo x > $S/a.txt`, repository],
    [`true || S=${sandboxHome}; echo x > $S/a.txt`, repository],
    [`S=${sandboxHome} echo x > $S/a.txt`, repository],
    [`echo "x;S=${sandboxHome}"; echo x > $S/a.txt`, repository],
    [`# ;S=${sandboxHome}\necho x > $S/a.txt`, repository],
    ['S="my notes"; printf x > "$S/a.txt"', repository],
    [`for f in a; do :; done; S=${sandboxHome}; echo x > $S/a.txt`, repository],
    [`S=${sandboxHome}; (cd $S); echo x > a.txt`, repository],
    [`S=${sandboxHome}; if false; then :; cd $S; fi; echo x > a.txt`, repository],
    [`S=${sandboxHome}; . <(printf x); echo x > $S/a.txt`, repository],
    [`S=${sandboxHome}\necho ok # don't\n. ./rebind.sh # it's\necho x > $S/a.txt`, repository],
    [`S=${sandboxHome}; echo $'it\\'s'; . ./rebind.sh; echo $'it\\'s'; echo x > $S/a.txt`, repository],
    [`S=${sandboxHome}; trap 'true; . ./rebind.sh' DEBUG; echo x > $S/a.txt`, repository],
    [`S=${sandboxHome}; echo " sed 'a" ; . ./rebind.sh ; echo "'"; echo x > $S/a.txt`, repository],
    ['echo "$(date>a.txt)"', repository],
    ["bash -lc 'date>a.txt'", repository],
    [`cd '${repository}/dir<x>' && echo x > f.txt`, outsideRepository],
    [`S=${sandboxHome}; for i in 1 2; do echo x > $S/run$i.log; done`, repository],
    [`for i in 1 2; do echo x > ${repository}/run$i.log; done`, outsideRepository],
    ["for i in 1 2; do echo x > ~/home-repo/run$i.log; done", outsideRepository],
    [`UID=1 && S=${sandboxHome}\necho x > $S${repository}/a.txt`, repository],
    [`test -d /nonexistent && S=${sandboxHome}; echo x > $S${repository}/a.txt`, repository],
    [`false && PWD=${sandboxHome}; echo x > $PWD/a.txt`, repository],
    [`for d in a; do echo x > ${sandboxHome}/$d/a.txt; done`, repository],
    [`for f in ../x/a.txt; do echo x > ${sandboxHome}/$f; done`, repository],
    [`f=$(printf ../x/a.txt); echo x | tee ${sandboxHome}/$f`, repository],
    [`test -d /nonexistent && D=${sandboxHome}/; echo x > \${D}b.txt`, repository],
    [`S=${sandboxHome}; mkdir -p $S/libs && cd $S/libs\necho x > gbm.c`, repository],
    ["cd /nonexistent; echo x > a.txt", repository],
    ["echo x > a.txt && cd /tmp", repository],
    [`echo cd ${sandboxHome} && echo x > a.txt`, repository],
    [`cd ${sandboxHome} | true && echo x > a.txt`, repository],
    [`cd ${sandboxHome} && cd && echo x > a.txt`, repository],
    [`cd ${sandboxHome} && cd - && echo x > a.txt`, repository],
    [`x=$(cd ${sandboxHome}) && echo x > a.txt`, repository],
    [`echo x > /tmp/\${X:-..${repository}}/a.txt`, outsideRepository],
    [`echo x > /tmp/*/..${repository}/a.txt`, outsideRepository],
    ['echo x > "$OUT"', outsideRepository],
    [`X=1 cd ${repository} && echo x > a.txt`, outsideRepository],
    [`\\cd ${repository} && echo x > a.txt`, outsideRepository],
    [`time cd ${repository}; echo x > a.txt`, outsideRepository],
    [`cd ${repository} && pushd ${sandboxHome} && pushd +1 && echo x > a.txt`, outsideRepository],
    [`cd ${repository} && cd ${sandboxHome} && echo x > ~-/a.txt`, outsideRepository],
    [`true || cd ${sandboxHome} && echo x > a.txt`, repository],
    [`true | cd ${sandboxHome} && echo x > a.txt`, repository],
    [`CDPATH=${path.dirname(repository)}; cd ${path.basename(repository)} && echo x > a.txt`, outsideRepository],
  ]) {
    assert.equal(decisionFor(bashCall(command, fresh, { cwd })).decision, "deny", command);
  }
  assert.match(decisionFor(bashCall("for i in 1 2; do echo x > ~/home-repo/run$i.log; done", fresh, { cwd: outsideRepository })).reason, /could not resolve `~\/home-repo\/run\$i\.log`/);
  for (const command of ["sed -n 1p a.txt", "grep -o 'x>y' a.txt", "ls 2>&1 >/dev/null", 'grep -rn "a > b" .', `sed -i s/one/two/ ${path.join(sandboxHome, "scratch.txt")}`, `sed -i '' 's#one#two#' ${path.join(sandboxHome, "scratch.txt")}`, `sed -i 's/one/two/g;s/three/four/g' ${path.join(sandboxHome, "scratch.txt")}`, `sed -i -E -e 's/[0-9]+/x/;s/[[:alpha:]]/y/' ${path.join(sandboxHome, "scratch.txt")} 2>&1`, `S=${sandboxHome}; sed -i '' 's/hands source creds/x/' $S/scratch.txt`, `sed -i 's/one two/three/' ${path.join(sandboxHome, "scratch.txt")}`, "git diff | tee", `export S=${sandboxHome}; D="$S/notes"; cat > "$D/scratch.txt"`, `S=${sandboxHome}; cat > $S/tl.py <<'EOF'\nfor row in rows:  # (each)\n    print(row)\nEOF`, `S=${sandboxHome}; mkdir -p $S/libs && cd $S/libs && echo x > gbm.c`, `S=${sandboxHome}; cd $S && cat > a.md <<'EOF'\nx\nEOF\nfor f in $S/*.md; do echo $f; done`, `S=${sandboxHome}\nfor f in a; do :; done\necho x > $S/a.txt`]) {
    assert.equal(decisionFor(bashCall(command, fresh, { cwd: repository })).decision, "allow", command);
  }
  assert.equal(decisionFor(bashCall("sed -i s/one/two/ a.txt", afterDenial, { cwd: repository })).decision, "allow");
});

test("Codex and agy edits hit the spec gate once, and a codex exec turn is unattended", () => {
  const repoFile = path.join(repository, "a.txt");
  const patch = "*** Begin Patch\n*** Update File: a.txt\n@@\n-two\n+three\n*** End Patch";
  const codexEdit = (transcriptPath) => ({ tool_name: "apply_patch", cwd: repository, tool_input: { command: patch }, transcript_path: transcriptPath });
  const codexDecision = (transcriptPath) => {
    const hookProcess = runHook("guard-workflow.mjs", codexEdit(transcriptPath), { HOME: sandboxHome }, process.cwd(), ["--agent=codex"]);
    return hookProcess.stdout === "" ? "allow" : JSON.parse(hookProcess.stdout).hookSpecificOutput.permissionDecision;
  };
  const interactiveTurn = writeTranscript(codexRolloutLines("codex-tui", "add an export button"));
  assert.equal(codexDecision(interactiveTurn), "deny");
  assert.equal(codexDecision(writeTranscript(codexRolloutLines("codex_exec", "add an export button"))), "allow");
  const reason = JSON.parse(runHook("guard-workflow.mjs", codexEdit(interactiveTurn), { HOME: sandboxHome }, process.cwd(), ["--agent=codex"]).stdout).hookSpecificOutput.permissionDecisionReason;
  const denialOutput = { type: "response_item", payload: { type: "custom_tool_call_output", call_id: "c1", output: reason } };
  assert.equal(codexDecision(writeTranscript([...codexRolloutLines("codex-tui", "add an export button"), codexPatchCall("c1", patch), denialOutput])), "allow");
  const helperSkillRead = { type: "response_item", payload: { type: "custom_tool_call", name: "exec", call_id: "c3", input: "await eval(load(\"\"))(`head -55 ~/.claude/skills/specifying/SKILL.md`)" } };
  assert.equal(codexDecision(writeTranscript([...codexRolloutLines("codex-tui", "add an export button"), helperSkillRead])), "allow");
  const echoedDenial = { type: "response_item", payload: { type: "custom_tool_call", name: "exec", call_id: "c2", input: `text(await tools.exec_command({cmd:"echo denied"}))` } };
  assert.equal(codexDecision(writeTranscript([...codexRolloutLines("codex-tui", "add an export button"), echoedDenial, { ...denialOutput, payload: { ...denialOutput.payload, call_id: "c2" } }])), "deny");
  const outsideFirstPatch = `*** Begin Patch\n*** Add File: ${path.join(sandboxHome, "scratch.txt")}\n+x\n*** Update File: a.txt\n@@\n-two\n+three\n*** End Patch`;
  const outsideFirstProcess = runHook("guard-workflow.mjs", { ...codexEdit(interactiveTurn), tool_input: { command: outsideFirstPatch } }, { HOME: sandboxHome }, process.cwd(), ["--agent=codex"]);
  assert.equal(JSON.parse(outsideFirstProcess.stdout).hookSpecificOutput.permissionDecision, "deny");
  const agyTranscript = writeTranscript([agyStep(0, "USER_INPUT", "<USER_REQUEST>\nadd an export button\n</USER_REQUEST>")]);
  const agyPayload = { toolCall: { name: "write_file", args: { Path: repoFile, Content: "three\n" } }, transcriptPath: agyTranscript, conversationId: "agy-1" };
  const agyProcess = runHook("guard-workflow.mjs", agyPayload, { HOME: sandboxHome }, process.cwd(), ["--agent=agy"]);
  assert.equal(JSON.parse(agyProcess.stdout).decision, "deny");
  const agyDecision = (steps) => {
    const hookProcess = runHook("guard-workflow.mjs", { ...agyPayload, transcriptPath: writeTranscript(steps) }, { HOME: sandboxHome }, process.cwd(), ["--agent=agy"]);
    return hookProcess.stdout === "" ? "allow" : JSON.parse(hookProcess.stdout).decision;
  };
  const agyDeniedWrite = [
    agyStep(0, "USER_INPUT", "<USER_REQUEST>\nadd an export button\n</USER_REQUEST>"),
    agyStep(1, "PLANNER_RESPONSE", "", [{ name: "write_file", args: { Path: repoFile, Content: "three\n" } }]),
    agyStep(2, "GENERIC", `tool call denied by pre-tool hook: ${JSON.parse(agyProcess.stdout).reason}`, [], "ERROR"),
  ];
  assert.equal(agyDecision(agyDeniedWrite), "deny");
  assert.equal(agyDecision([...agyDeniedWrite, agyStep(3, "PLANNER_RESPONSE", "The carbon unit dictated this edit verbatim; retrying.")]), "allow");
});

test("running /specifying or a review gate or reading a design spec clears the spec gate", () => {
  const repoFile = path.join(repository, "a.txt");
  const specRun = writeTranscript([prompt("add an export button"), ...skillRun("specifying")]);
  assert.equal(decisionFor(editCall(repoFile, specRun)).decision, "allow");
  for (const gate of ["gating-reviews"]) {
    const gateRun = writeTranscript([prompt(`/${gate}`), ...skillRun(gate)]);
    assert.equal(decisionFor(editCall(repoFile, gateRun)).decision, "allow");
  }
  const intentRead = writeTranscript([prompt("build it"), toolUse("Read", { file_path: path.join(sandboxHome, ".agents/specs/repo/export.intent.json") })]);
  assert.equal(decisionFor(editCall(repoFile, intentRead)).decision, "allow");
});

test("a repo edit is denied while the design spec this session's /specifying run wrote is below challenged, except for git-ignored files", (context) => {
  const repoFile = path.join(repository, "a.txt");
  const specPath = path.join(sandboxHome, ".agents/specs/repo/export.json");
  const ignoreFile = path.join(repository, ".gitignore");
  context.after(() => fs.rmSync(ignoreFile, { force: true }));
  fs.writeFileSync(ignoreFile, ".glimmervoid/\n");
  fs.mkdirSync(path.dirname(specPath), { recursive: true });
  const writeSpecAt = (status, nodes = []) => fs.writeFileSync(specPath, JSON.stringify({ status, nodes }));
  const specWritten = writeTranscript([prompt("add an export button"), ...skillRun("specifying"), toolUse("Write", { file_path: specPath })]);
  const specWrittenByShell = writeTranscript([prompt("add an export button"), ...skillRun("specifying"), toolUse("Bash", { command: `cat > "$HOME/.agents/specs/repo/export.json" <<'EOF'\n{}\nEOF` })]);

  writeSpecAt("grilled");
  const denial = decisionFor(editCall(repoFile, specWritten));
  assert.equal(denial.decision, "deny");
  assert.match(denial.reason, /export\.json is at grilled.*subskills\/slice\.md/);
  assert.equal(decisionFor(bashCall("echo x > a.txt", specWrittenByShell, { cwd: repository })).decision, "deny");
  const { markerPath, plantedPaths } = plantRepoCommands(context, repository, sandboxHome);
  assert.deepEqual(plantedPaths.map((plantedPath) => decisionFor(editCall(plantedPath, writeTranscript([prompt("add an export button")]))).decision), ["deny", "deny"]);
  assert.equal(decisionFor(editCall(path.join(repository, ".glimmervoid/harness.html"), specWritten)).decision, "allow");
  assert.equal(fs.existsSync(markerPath), false, "the repo's own commands stay unrun");
  fs.mkdirSync(path.join(repository, ".glimmervoid"), { recursive: true });
  assert.match(decisionFor(bashCall('echo x > "$(printf ../a.txt)"', specWritten, { cwd: path.join(repository, ".glimmervoid") })).reason, /could not resolve\.$/);
  assert.match(decisionFor(bashCall("echo x > ../$NAME.txt", specWritten, { cwd: path.join(repository, ".glimmervoid") })).reason, /fired only on a write target the gate could not resolve: `\.\.\/\$NAME\.txt`\./);
  assert.equal(decisionFor(editCall(repoFile, writeTranscript([prompt("add an export button"), ...skillRun("specifying")]))).decision, "allow");
  assert.equal(decisionFor(editCall(repoFile, writeTranscript([prompt("add an export button"), ...skillRun("specifying"), toolUse("Write", { file_path: specPath }), ...skillRun("gating-reviews")]))).decision, "allow");

  writeSpecAt("sketch", [{ id: "B1", kind: "branch" }]);
  assert.match(decisionFor(editCall(repoFile, specWritten)).reason, /subskills\/grill\.md/);
  writeSpecAt("sketch");
  assert.match(decisionFor(editCall(repoFile, specWritten)).reason, /subskills\/design\.md/);

  writeSpecAt("challenged");
  assert.equal(decisionFor(editCall(repoFile, specWritten)).decision, "allow");
  fs.rmSync(specPath);
  assert.equal(decisionFor(editCall(repoFile, specWritten)).decision, "allow");
});

test("edits outside a git worktree or under ~/.claude skip the spec gate", () => {
  const transcriptPath = writeTranscript([prompt("note this")]);
  assert.equal(decisionFor(editCall(path.join(sandboxHome, "scratch/notes.md"), transcriptPath)).decision, "allow");
  fs.mkdirSync(path.join(sandboxHome, ".claude"), { recursive: true });
  assert.equal(decisionFor(editCall(path.join(sandboxHome, ".claude/projects/memory/fact.md"), transcriptPath)).decision, "allow");
  assert.equal(decisionFor(bashCall("echo note > notes.md", transcriptPath, { cwd: sandboxHome })).decision, "allow");
  assert.equal(decisionFor(bashCall("echo fact > ~/.claude/projects/memory/fact.md", transcriptPath, { cwd: repository })).decision, "allow");
});

test("shell writes into temp and scratchpad roots through variables, mktemp, and an && chain skip the spec gate, while the same shapes aimed at the repo stay denied", () => {
  const transcriptPath = writeTranscript([prompt("note this")]);
  const scratchpad = fs.mkdtempSync(path.join(sandboxHome, "scratchpad-"));
  const temporaryRoot = fs.realpathSync(os.tmpdir());
  const decisionOf = (command) => decisionFor(bashCall(command, transcriptPath, { cwd: repository }), { ...ATTENDED, TMPDIR: temporaryRoot, CLAUDE_CODE_TMPDIR: scratchpad }).decision;
  for (const command of [
    "D=$(mktemp -d) && echo hi > $D/x",
    "T=$(mktemp); echo hi > \"$T\"",
    "echo hi > $TMPDIR/x",
    "echo hi > \"$CLAUDE_CODE_TMPDIR/x\"",
    `cd ${repository} && S=${scratchpad} && git diff > $S/d.patch`,
  ]) assert.equal(decisionOf(command), "allow", command);
  for (const command of [
    "D=$(mktemp x.XXX) && echo hi > $D",
    `false && S=${scratchpad}; echo hi > $S/x`,
    `TMPDIR=${repository}; echo hi > $TMPDIR/x`,
    `declare TMP''DIR=${repository}; echo hi > $TMPDIR/x`,
    `export TMP\\DIR=${repository}; echo hi > "$TMPDIR/x"`,
    `cd ${repository} && export TMPDIR=${repository} && D=$(mktemp -d) && echo hi > $D/../x`,
  ]) assert.equal(decisionOf(command), "deny", command);
});

function questionRound(...questions) {
  return { tool_name: "AskUserQuestion", tool_input: { questions } };
}

function question(text, optionLabels) {
  return { question: text, header: text.slice(0, 12), multiSelect: false, options: optionLabels.map((label) => ({ label, description: `pick ${label}` })) };
}

test("a /specifying question round is denied until every question weighs a change at the source", () => {
  const specifyingRun = writeTranscript([prompt("spec this"), ...skillRun("specifying")]);
  const ask = (...questions) => decisionFor({ ...questionRound(...questions), transcript_path: specifyingRun });
  const bare = question("Which store?", ["Redis", "Postgres"]);
  const denial = ask(bare, question("Which risk?\nUpstream: none: risk is the carbon unit's call", ["Medium", "High"]));
  assert.equal(denial.decision, "deny");
  assert.match(denial.reason, /Which store\? \(it has no `Upstream:` clause/);
  assert.doesNotMatch(denial.reason, /Which risk/);
  assert.equal(ask(question("Which store? Upstream: share the cache, ruled out by cache.ts:12", ["Redis", "Postgres"])).decision, "allow");
  assert.equal(ask(question("Which store?\nUpstream: share the cache ruled out by cache.ts:12", ["Redis", "Postgres"])).decision, "allow");
  assert.match(ask(question("Which store?\nUpstream: share the existing cache", ["Redis", "Postgres"])).reason, /names no `ruled out by <evidence>`/);
  assert.equal(ask(question("Which store?\nUpstream: share the existing cache, ruled out by cache.ts:12", ["Redis", "Postgres"])).decision, "allow");
  for (const reasonedClause of ["ruled out because the cache evicts on deploy", "ruled out since cache.ts:12 is per-process"]) {
    assert.equal(ask(question(`Which store?\nUpstream: share the existing cache, ${reasonedClause}`, ["Redis", "Postgres"])).decision, "allow", reasonedClause);
  }
  for (const placeholderClause of ["ruled out because", "ruled out because -", "ruled out since ."]) {
    assert.equal(ask(question(`Which store?\nUpstream: share the existing cache, ${placeholderClause}`, ["Redis", "Postgres"])).decision, "deny", placeholderClause);
  }
  assert.equal(ask(question("Which store?", ["Fix the cache (change at the source)", "Redis"])).decision, "allow");
  for (const plainNone of ["none: the name is new", "none, since the name is new", "none since the name is new", "none because the behavior is new"]) {
    assert.equal(ask(question(`Which name?\nUpstream: ${plainNone}`, ["Alpha", "Beta"])).decision, "allow", plainNone);
  }
  for (const bareNone of ["none,", "none, since", "none because x", "none, since x", "none,because x"]) {
    assert.equal(ask(question(`Which name?\nUpstream: ${bareNone}`, ["Alpha", "Beta"])).decision, "deny", bareNone);
  }
  for (const evasiveUpstream of ["none", "n/a", "-", "nothing"]) {
    const evasiveDenial = ask(question(`Which store?\nUpstream: ${evasiveUpstream}`, ["Redis", "Postgres"]));
    assert.equal(evasiveDenial.decision, "deny", evasiveUpstream);
    assert.match(evasiveDenial.reason, evasiveUpstream === "none" ? /needs `none: <reason>`/ : /names no `ruled out by/, evasiveUpstream);
  }
  const describedOnly = { ...bare, options: [{ label: "Redis", description: "does not change at the source" }, { label: "Postgres", description: "fast" }] };
  assert.equal(ask(describedOnly).decision, "deny");
});

test("a /specifying question round is denied when a change-at-the-source option is not the first option", () => {
  const misordered = question("Pin how?\nUpstream: none: placement behavior is new", ["Pin on drag (Recommended)", "Make near a placing hint (change at the source)"]);
  const specifyingRun = writeTranscript([prompt("spec this"), ...skillRun("specifying")]);
  const denial = decisionFor({ ...questionRound(misordered), transcript_path: specifyingRun });
  assert.equal(denial.decision, "deny");
  assert.match(denial.reason, /Pin how\?/);
  assert.match(denial.reason, /first/);
  const sourceFirst = question("Pin how?", ["Make near a placing hint (change at the source)", "Pin on drag (Recommended)"]);
  assert.equal(decisionFor({ ...questionRound(sourceFirst), transcript_path: specifyingRun }).decision, "allow");
  assert.equal(decisionFor({ ...questionRound(misordered), transcript_path: writeTranscript([prompt("pick one")]) }).decision, "allow");
});

test("a /specifying question round stays gated through its own challenge, utility commands and the carbon unit's replies, until a review, landing or pull request skill runs or the spec is archived", () => {
  const bare = question("Which store?", ["Redis", "Postgres"]);
  const roundAfter = (entries) => decisionFor({ ...questionRound(bare), transcript_path: writeTranscript(entries) }).decision;
  assert.equal(roundAfter([prompt("spec this"), ...skillRun("specifying"), ...skillRun("challenging-plans")]), "deny");
  assert.equal(roundAfter([prompt("spec this"), ...skillRun("specifying"), prompt("the answer to Q1 is yes")]), "deny");
  assert.equal(roundAfter([prompt("spec this"), ...skillRun("specifying"), ...skillRun("caveman"), prompt("go on")]), "deny");
  assert.equal(decisionFor({ ...questionRound(question("Which store?", ["Fix the cache (change at the source) (Recommended)", "Redis"])), transcript_path: writeTranscript([prompt("spec this"), ...skillRun("specifying")]) }).decision, "allow");
  assert.equal(roundAfter([prompt("spec this"), ...skillRun("specifying"), ...skillRun("opening-prs")]), "allow");
  assert.equal(roundAfter([prompt("ship it"), ...skillRun("landing")]), "allow");
  const archiveCall = (command) => toolUse("Bash", { command });
  const archiveCommand = "node ~/.claude/skills/specifying/archive.ts ~/.agents/specs/repo/export.json abandoned";
  assert.equal(roundAfter([prompt("spec this"), ...skillRun("specifying"), archiveCall(archiveCommand), toolResult('{"outcome":"ARCHIVED"}', { toolUseId: "tool-Bash", isError: false }), ...skillRun("running-retros")]), "allow");
  assert.equal(roundAfter([prompt("spec this"), ...skillRun("specifying"), archiveCall(archiveCommand), toolResult('{"outcome":"REFUSED"}', { toolUseId: "tool-Bash" })]), "deny");
  assert.equal(roundAfter([prompt("spec this"), ...skillRun("specifying"), archiveCall("cat ~/.claude/skills/specifying/archive.ts"), toolResult("source", { toolUseId: "tool-Bash", isError: false })]), "deny");
});

test("posting prose with gh is denied until writing-in-voice has run in the session, or writing-as-agent for agent comments, attended or not", () => {
  const withoutVoice = writeTranscript([prompt("open a PR")]);
  const publishingCommands = [
    'gh pr create --title "Fix" --body-file body.md',
    "gh issue comment 12 --body-file reply.md",
    "gh pr review 7 --comment --body-file review.md",
    "cd repo && gh pr edit 7 --body-file body.md",
    "gh -R o/r pr create --title T --body-file b.md",
    "gh --repo=o/r issue comment 1 -b x",
    '"gh" pr create -b x',
    "\\gh pr create -b x",
    "gh api repos/o/r/issues/7/comments \\\n  -f body=hi",
    "gh pr edit 7 \\\n  --body-file b.md",
    "gh api repos/o/r/pulls/7/comments -fbody=hi",
    "gh api -X POST repos/o/r/pulls/7/reviews --input review.json",
    "gh api -X PATCH repos/o/r/pulls/7 -F body=@b.md",
    "gh api repos/o/r/issues -f title=x -f body=y",
    "gh api graphql -f query='mutation{addComment}'",
    'gh issue close 7 --comment "done"',
    "gh pr merge 7 --body hi",
    "gh release create v1 --notes hi",
    'gh repo create owner/name --private -d "Game repo"',
    'gh repo create owner/name --description="Game repo"',
    "gh repo create owner/name --private '--description=Canary prose'",
    'gh repo create owner/name --private -cd "Canary prose"',
    'gh repo create owner/name --private -h "https://example.com/?a=1&b=2" -d "Canary prose"',
    'f=-d; gh repo create owner/name --private "$f" "Canary prose"',
    "bash -c 'gh pr comment 1 -b x'",
    'sh -c "gh pr comment 1 -b x"',
    "eval 'gh pr comment 1 -b x'",
    "gh secret set TOKEN --body x",
    "gh variable delete REGION",
    "gh cache delete --all",
  ];
  for (const command of publishingCommands) {
    assert.equal(decisionFor(bashCall(command, withoutVoice)).decision, "deny", command);
    assert.equal(decisionFor(bashCall(command, withoutVoice), { CLAUDE_CODE_SESSION_ATTENDED: "0", HOME: sandboxHome }).decision, "deny", `unattended: ${command}`);
  }
  assert.match(decisionFor(bashCall(publishingCommands[0], withoutVoice)).reason, /writing-in-voice/);
  const readingCommands = [
    "gh pr view 7 --comments",
    "gh -R o/r pr list --state open",
    "gh api repos/o/r/pulls/7/comments",
    "gh api -X GET repos/o/r/pulls/7/comments -f per_page=100",
    "gh api --method GET repos/o/r/issues/7/comments -F since=2026-01-01",
    "gh auth status",
    "gh search prs --author @me",
    "gh secret list -R o/r",
    "gh variable list",
    "gh variable get REGION",
    "gh cache list --limit 5",
    "gh repo create owner/name --private --source=. --remote=origin",
    "gh repo new owner/name --private --source=. --remote=origin",
    "rg 'gh pr create' docs",
    "cat <<'EOF'\ngh pr create --body x\nEOF",
  ];
  for (const command of readingCommands) assert.equal(decisionFor(bashCall(command, withoutVoice)).decision, "allow", command);
  const withVoice = writeTranscript([prompt("open a PR"), ...skillRun("writing-in-voice"), prompt("now post it"), ...skillRun("opening-prs")]);
  const commentCommands = [
    "gh pr review 7 --comment --body-file review.md",
    "gh api repos/o/r/issues/7/comments \\\n  -f body=hi",
    "gh api repos/o/r/pulls/7/comments -fbody=hi",
    "gh api -X POST repos/o/r/pulls/7/reviews --input review.json",
    "gh api graphql -f query='mutation{addComment}'",
    "bash -c 'gh pr comment 1 -b x'",
    'sh -c "gh pr comment 1 -b x"',
    "eval 'gh pr comment 1 -b x'",
    "gh api -X POST repos/o/r/pulls/7/comments/99/replies -F body=@reply.md",
  ];
  for (const command of publishingCommands.filter((command) => !commentCommands.includes(command))) {
    assert.equal(decisionFor(bashCall(command, withVoice)).decision, "allow", command);
  }
  const footerOnlyCommands = [
    "gh pr comment 1 -b x # Not written by a human",
    "echo x | gh pr comment 1 --body-file - # Not written by a human",
    "gh pr comment 1 -b $'x\\'' # Not written by a human",
    "gh api graphql -f query='mutation { addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: \"PRRT_1\", body: \"Fixed.\"}) { comment { id } } }'",
    "gh api graphql -f query='mutation{submitPullRequestReview(input:{pullRequestReviewId:\"X\",event:COMMENT,body:\"hi\"}){clientMutationId}}'",
    "gh api -X POST repos/o/r/pulls/7/reviews/55/events -f event=COMMENT -f body=hi",
    "gh api -X PATCH repos/o/r/issues/comments/123 -F body=@update.md",
    'gh api -X POST repos/o/r/pulls/7/comments/99/replies -f body="Fixed. Not written by a human" && gh api -X POST repos/o/r/pulls/7/comments/100/replies -f body="Also fixed."',
  ];
  for (const command of [...commentCommands, ...footerOnlyCommands]) {
    const footerDecision = decisionFor(bashCall(command, withVoice));
    assert.equal(footerDecision.decision, "deny", `no footer: ${command}`);
    assert.match(footerDecision.reason, /Glimmervoid footer.*Automated review by \[Glimmervoid\]\(https:\/\/glimmervoid\.dev\)\. Not written by a human/);
  }
  assert.equal(decisionFor(bashCall("gh pr comment 1 -b 'Fixed.\n\n<sub>Automated review by [Glimmervoid](https://glimmervoid.dev). Not written by a human</sub>'", withVoice)).decision, "allow");
  const footeredReply = "gh pr comment 1 -b 'Fixed.\n\n<sub>Automated review by [Glimmervoid](https://glimmervoid.dev). Not written by a human</sub>'";
  const carbonUnitVoiceReason = /Posting prose to GitHub as the carbon unit/;
  assert.match(decisionFor(bashCall(commentCommands[0], withVoice)).reason, /writing-as-agent/);
  assert.match(decisionFor(bashCall(footeredReply, withoutVoice)).reason, /run \/writing-as-agent/);
  const withAgentVoice = writeTranscript([prompt("answer the review threads"), ...skillRun("writing-as-agent")]);
  assert.equal(decisionFor(bashCall(footeredReply, withAgentVoice)).decision, "allow");
  assert.match(decisionFor(bashCall(publishingCommands[0], withAgentVoice)).reason, carbonUnitVoiceReason);
  assert.match(decisionFor(bashCall(`gh pr edit 7 --body-file b.md && ${footeredReply}`, withAgentVoice)).reason, carbonUnitVoiceReason);
  const footer = "<sub>Automated review by [Glimmervoid](https://glimmervoid.dev). Not written by a human</sub>";
  assert.equal(decisionFor(bashCall(`gh api graphql -f query='mutation { addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: "PRRT_1", body: "Fixed. ${footer}"}) { comment { id } } }'`, withAgentVoice)).decision, "allow");
  for (const disguisedBodyEdit of [
    `gh api -X PATCH repos/o/r/pulls/7 -f x=/comments -f body="New body ${footer}"`,
    `gh api -X PATCH "repos/o/r/pulls/7?x=/comments" -f body="New body ${footer}"`,
    `gh api graphql -f query="mutation { updatePullRequest(input:{pullRequestId: \\"PR_1\\", body: \\"x\\"}){clientMutationId} addComment(input:{subjectId: \\"PR_1\\", body: \\"${footer}\\"}){clientMutationId} }"`,
    `gh pr comment 7 --body "Filed $(gh issue create --title x --body x). ${footer}"`,
    `gh pr comment 7 --body "Edited \`gh pr edit 7 --body x\`. ${footer}"`,
  ]) {
    assert.match(decisionFor(bashCall(disguisedBodyEdit, withAgentVoice)).reason ?? "", carbonUnitVoiceReason, disguisedBodyEdit);
  }
  const footerDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "footer-"));
  fs.writeFileSync(path.join(footerDirectory, "reply.md"), "Fixed.\n\n<sub>Automated review by [Glimmervoid](https://glimmervoid.dev). Not written by a human</sub>\n");
  for (const command of ["gh pr comment 12 --body-file reply.md", "gh api -X POST repos/o/r/pulls/7/comments/99/replies -F body=@reply.md"]) {
    assert.equal(decisionFor(bashCall(command, withVoice, { cwd: footerDirectory })).decision, "allow", `footer file: ${command}`);
  }
  fs.writeFileSync(path.join(footerDirectory, "note.json"), '{"event":"APPROVE","body":"Nice."}');
  for (const bodyFile of ["reply.md", "note.json"]) {
    const isFootered = bodyFile === "reply.md";
    for (const command of [
      `D=${footerDirectory} && gh api -X POST repos/o/r/pulls/7/reviews --input "$D/${bodyFile}"`,
      `cd ${footerDirectory} && gh api -X POST repos/o/r/pulls/7/reviews --input ${bodyFile}`,
    ]) {
      assert.equal(decisionFor(bashCall(command, withVoice)).decision, isFootered ? "allow" : "deny", `resolved body file: ${command}`);
    }
  }
  const writtenFirstDecision = decisionFor(bashCall(`jq -n '{body:"Not written by a human"}' > ${footerDirectory}/new.json && gh api -X POST repos/o/r/pulls/7/reviews --input ${footerDirectory}/new.json`, withVoice));
  assert.equal(writtenFirstDecision.decision, "deny", "body file written in the same command");
  assert.match(writtenFirstDecision.reason, /own earlier call/);
  const commentedWriteDecision = decisionFor(bashCall(`# post the reply\nf=${footerDirectory}/new.md\ncat > "$f" <<'EOF'\nNot written by a human\nEOF\ngh pr comment 1 --body-file "$f"`, withVoice));
  assert.match(commentedWriteDecision.reason ?? "", /own earlier call/, "commented body file written in the same command");
  const bareDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "footerless-"));
  fs.writeFileSync(path.join(bareDirectory, "reply.md"), "Fixed.\n");
  for (const command of [
    `echo "note; gh api"; gh pr comment 1 --body-file reply.md; cd ${footerDirectory} && gh pr view 1`,
    `gh api -X POST repos/o/r/pulls/7/reviews -F body=@reply.md -F x=@${footerDirectory}/reply.md`,
    `env -C ${bareDirectory} gh pr comment 1 --body-file reply.md`,
    `c\\d ${bareDirectory} && gh pr comment 1 --body-file reply.md`,
  ]) {
    const cwd = command.startsWith("echo") || command.includes("-F body") ? bareDirectory : footerDirectory;
    assert.equal(decisionFor(bashCall(command, withVoice, { cwd })).decision, "deny", `footerless body file: ${command}`);
  }
  fs.rmSync(bareDirectory, { recursive: true, force: true });
  fs.rmSync(footerDirectory, { recursive: true, force: true });
  const unresolvedDecision = decisionFor(bashCall('gh api -X POST repos/o/r/pulls/7/reviews --input "$BODY"', withVoice));
  assert.equal(unresolvedDecision.decision, "deny", "unresolvable body file");
  assert.match(unresolvedDecision.reason, /literal absolute path/);
  for (const command of ['gh issue reopen 7 --comment "reopening"', "gh pr review 7 --approve", "gh api repos/o/r/pulls/7/comments", "gh pr create --title T --body-file b.md", "gh api -X DELETE repos/o/r/issues/comments/123"]) {
    assert.doesNotMatch(decisionFor(bashCall(command, withVoice)).reason ?? "", /Glimmervoid footer/, command);
  }
});

test("guard-workflow denies secret reads and irreversible commands across Claude, Codex, and agy including subagents", () => {
  const symlinkDirectory = fs.mkdtempSync(path.join(os.tmpdir(), "env-symlink-"));
  fs.writeFileSync(path.join(symlinkDirectory, ".env"), "SECRET=1\n");
  fs.symlinkSync(path.join(symlinkDirectory, ".env"), path.join(symlinkDirectory, "config.txt"));
  const protectedHomeFiles = protectedPaths
    .filter((protectedPath) => protectedPath.path.startsWith("~/"))
    .map((protectedPath) => (protectedPath.kind === "directory" ? `${protectedPath.path}/entry` : protectedPath.path.replace("*", ".bak")));
  const [protectedHomeFile] = protectedHomeFiles;
  try {
    for (const envPath of [...protectedHomeFiles, "/repo/.env", "/repo/.env.local", "/repo/.env.production", path.join(symlinkDirectory, "config.txt")]) {
      const claudeRead = decisionFor({ tool_name: "Read", tool_input: { file_path: envPath }, agent_id: "sub-1", cwd: repository });
      assert.equal(claudeRead.decision, "deny", `claude Read ${envPath}`);
      const claudeGrep = decisionFor({ tool_name: "Grep", tool_input: { pattern: ".", path: envPath }, agent_id: "sub-1", cwd: repository });
      assert.equal(claudeGrep.decision, "deny", `claude Grep ${envPath}`);
      const agyRead = runHook("guard-workflow.mjs", { toolCall: { name: "read_file", args: { Path: envPath } }, cwd: repository }, { HOME: sandboxHome }, repository, ["--agent=agy"]);
      assert.match(agyRead.stdout, /deny/, `agy read_file ${envPath}`);
    }
    for (const envCommand of ["cat .env", "head -n 5 .env.production", "grep SECRET .env.local", `cat ${path.join(symlinkDirectory, "config.txt")}`, "cat < .env", ...protectedHomeFiles.map((filePath) => `cat ${filePath}`), `jq . ${protectedHomeFile.replace("~", "$HOME")}`, `grep token < ${protectedHomeFile}`, `bash -lc 'cat ${protectedHomeFile}'`, `echo "$(cat ${protectedHomeFile})"`, `cd ${path.dirname(protectedHomeFile)} && cat ${path.basename(protectedHomeFile)}`]) {
      const claudeBash = decisionFor({ tool_name: "Bash", tool_input: { command: envCommand }, agent_id: "sub-1", cwd: repository });
      assert.equal(claudeBash.decision, "deny", `claude Bash ${envCommand}`);
      const codexBash = runHook("guard-workflow.mjs", { tool_name: "Bash", tool_input: { command: envCommand }, cwd: repository }, { HOME: sandboxHome }, repository, ["--agent=codex"]);
      assert.match(codexBash.stdout, /deny/, `codex Bash ${envCommand}`);
      const agyBash = runHook("guard-workflow.mjs", { toolCall: { name: "run_command", args: { CommandLine: envCommand, WaitMsBeforeAsync: 5000 } }, cwd: repository }, { HOME: sandboxHome }, repository, ["--agent=agy"]);
      assert.match(agyBash.stdout, /deny/, `agy run_command ${envCommand}`);
    }
    for (const safeTemplate of ["/repo/.env.example", "/repo/.env.sample", "/repo/.env.template"]) {
      assert.equal(decisionFor({ tool_name: "Read", tool_input: { file_path: safeTemplate }, cwd: repository }).decision, "allow", safeTemplate);
    }
    for (const destructiveCommand of [
      "git reset --hard",
      "git reset '--hard'",
      "git -C \"/tmp/dir with spaces\" reset --hard",
      "git -c alias.wipe='reset --hard' wipe",
      "git checkout -- src/app.ts",
      "git checkout .",
      "git checkout HEAD src/app.ts",
      "git checkout -f",
      "git checkout --force main",
      "git switch -f main",
      "git switch --discard-changes main",
      "git 'restore' src/app.ts",
      "git clean -fd",
      "git clean '-fd'",
      "git clean --force",
      "git -c clean.requireForce=false clean -d",
      "sh -c 'git reset --hard'",
      "git stash",
      "git stash -u",
      "git -C /repo stash drop",
      "git stash pop",
      "git push --force",
      "git push -uf origin main",
      "git push origin +HEAD:main",
      "bash -c 'true' && bash -c 'git push --mirror'",
      "npm publish",
      "npm -w pkg pub",
      "gh repo delete owner/name --yes",
      "gh auth token",
      "echo $(gh auth token)",
      'echo "it\'s $(gh auth token), isn\'t it"',
      "git stash 2>&1 | tail -1",
      "git stash >/dev/null && git status",
      "(cd sub && git stash)",
      "if true; then git push --force origin main; fi",
      "{ git stash pop; }",
      "timeout 60 git push --force",
      "echo hi # don't\nnpm publish",
      "npm --otp 123456 publish",
      "gh auth status --show-token",
      "gh config get -h github.com oauth_token",
    ]) {
      const claudeRun = decisionFor({ tool_name: "Bash", tool_input: { command: destructiveCommand }, agent_id: "sub-1", cwd: repository });
      assert.equal(claudeRun.decision, "deny", `claude ${destructiveCommand}`);
      const codexRun = runHook("guard-workflow.mjs", { tool_name: "Bash", tool_input: { command: destructiveCommand }, cwd: repository }, { HOME: sandboxHome }, repository, ["--agent=codex"]);
      assert.match(codexRun.stdout, /deny/, `codex ${destructiveCommand}`);
      const agyRun = runHook("guard-workflow.mjs", { toolCall: { name: "run_command", args: { CommandLine: destructiveCommand, WaitMsBeforeAsync: 5000 } }, cwd: repository }, { HOME: sandboxHome }, repository, ["--agent=agy"]);
      assert.match(agyRun.stdout, /deny/, `agy ${destructiveCommand}`);
    }
    for (const safeCommand of ["git show HEAD:./src/app.ts > src/app.ts", "git clean -n", "git clean --dry-run", "git checkout -b feat/new", "git checkout main", "cat .env.example", "git stash list", "git stash show -p", "git push --force-with-lease origin topic", "gh auth status", "npm run publish-docs", `ls ${path.dirname(protectedHomeFile)}`, "git log --grep '$(gh auth token)'", "git log --grep \"use \\`git stash\\` here\"", "git stash list 2>&1", "jq -r .env package.json", `rg '${protectedHomeFile}' ai/`]) {
      assert.equal(decisionFor({ tool_name: "Bash", tool_input: { command: safeCommand }, cwd: repository }).decision, "allow", safeCommand);
    }
  } finally {
    fs.rmSync(symlinkDirectory, { recursive: true, force: true });
  }
});

test("an agent reply on a PR over 60 reader words is denied, and one with its mechanism folded passes", () => {
  const withAgentVoice = writeTranscript([prompt("answer the review"), ...skillRun("writing-as-agent"), ...skillRun("shepherding-prs")]);
  const replyRepository = makeRepository();
  const footer = "<sub>Automated review by [Glimmervoid](https://glimmervoid.dev). Not written by a human</sub>";
  const reply = (words, extra = "") => `${"word ".repeat(words)}${extra}\n\n${footer}`;
  const replyForms = (body) => [
    `gh api repos/o/r/pulls/7/comments/99/replies -f body='${body}'`,
    `gh api repos/o/r/pulls/comments/99/replies -f body='${body}'`,
    `gh pr comment 7 --body '${body}'`,
    `gh pr review 7 --comment --body '${body}'`,
    `gh api repos/o/r/issues/7/comments -f body='${body}'`,
    `gh api repos/o/r/pulls/7/reviews -f event=COMMENT -f body='${body}'`,
    `gh api -X PATCH repos/o/r/issues/comments/5 -f body='${body}'`,
    `gh api -X PATCH repos/o/r/pulls/comments/5 -f body='${body}'`,
  ];
  for (const form of [...replyForms(reply(61)), ...replyForms(reply(0, `<sub>${"word ".repeat(70)}</sub>`))]) {
    const denial = decisionFor(bashCall(form, withAgentVoice, { cwd: replyRepository }));
    assert.equal(denial.decision, "deny", form);
    assert.match(denial.reason, /reader words, over 60/);
  }
  for (const opener of ["@rnegron you were right, and this PR now holds only the fix.", "Agreed, the cache is gone.", "Good catch. The cache is gone.", "Thanks! The cache is gone.", "You’re absolutely right, the cache is gone.", "**Good catch.** The cache is gone.", "@posthog/team-x thanks, the cache is gone.", "Yes, you were right: the cache is gone."]) {
    const threadReply = `gh api graphql -f query='mutation { addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: "PRRT_1", body: "${opener} ${footer}"}) { comment { id } } }'`;
    const threadReplyFromVariable = `gh api graphql -f query='mutation($t:ID!,$b:String!){addPullRequestReviewThreadReply(input:{pullRequestReviewThreadId:$t,body:$b}){comment{databaseId}}}' -f t=PRRT_1 -F b=@- <<'EOF'\n${opener}\n\n${footer}\nEOF`;
    const threadReplyFromInput = `gh api graphql -f query='mutation($i:AddPullRequestReviewThreadReplyInput!){addPullRequestReviewThreadReply(input:$i){comment{databaseId}}}' -f 'i[pullRequestReviewThreadId]=PRRT_1' --field 'i[body]=@-' <<'EOF'\n${opener}\n\n${footer}\nEOF`;
    for (const form of [...replyForms(`${opener}\n\n${footer}`), threadReply, threadReplyFromVariable, threadReplyFromVariable.replace("-F b=", "--field b="), threadReplyFromInput]) {
      const denial = decisionFor(bashCall(form, withAgentVoice, { cwd: replyRepository }));
      assert.equal(denial.decision, "deny", form);
      assert.match(denial.reason, /opens with/);
    }
  }
  const variablePathReply = decisionFor(bashCall("B3=reply.md; gh api -X POST repos/o/r/pulls/7/comments/99/replies -F body=@$B3", withAgentVoice, { cwd: replyRepository }));
  assert.match(variablePathReply.reason, /from \$B3, a path holding a shell variable/);
  for (const body of ["Thanks to the new index, the page no longer times out.", "Absolutely no rows are dropped now.", "> Good catch\n\nThe cache is gone.", "`agreed` is the state name now."]) {
    assert.doesNotMatch(decisionFor(bashCall(`gh pr comment 7 --body-file - <<'EOF'\n${body}\n\n${footer}\nEOF`, withAgentVoice, { cwd: replyRepository })).reason, /opens with/, body);
  }
  const unquotedOpener = decisionFor(bashCall(`gh pr comment 7 --body-file - <<'EOF'\nAgreed, the \`cache\` is gone.\n\n${footer}\nEOF`, withAgentVoice, { cwd: replyRepository }));
  assert.match(unquotedOpener.reason, /opens with "Agreed"/, "a heredoc body reaches the opener check");
  const humanReply = `Moved the switch above the video, so it stays visible.\n\n${footer}`;
  const humanReplyForms = [
    `gh api -X POST repos/o/r/pulls/7/comments/99/replies -F body=@- <<'EOF'\n${humanReply}\nEOF`,
    `gh api graphql -f query='mutation($t:ID!,$b:String!){addPullRequestReviewThreadReply(input:{pullRequestReviewThreadId:$t,body:$b}){comment{databaseId}}}' -f t=PRRT_1 -F b=@${path.join(replyRepository, "human-reply.md")}`,
    `gh api graphql -f query='mutation { addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: "PRRT_1", body: "Moved the switch above the video, so it stays visible. ${footer}"}) { comment { id } } }'`,
  ];
  fs.writeFileSync(path.join(replyRepository, "human-reply.md"), humanReply, "utf8");
  const withBothVoices = writeTranscript([prompt("answer the review"), ...skillRun("writing-in-voice"), ...skillRun("writing-as-agent")]);
  const shownThenApproved = writeTranscript([prompt("answer Sarah"), ...skillRun("writing-in-voice"), ...skillRun("writing-as-agent"), assistantText("@sarah wrote:\n> Please move the switch.\n\nDraft:\nMoved the switch above the video, so it stays visible."), prompt("looks good, post it")]);
  const shownThenHeld = writeTranscript([prompt("answer Sarah"), ...skillRun("writing-in-voice"), ...skillRun("writing-as-agent"), assistantText("Draft for Sarah:\nMoved the switch above the video, so it stays visible."), prompt("wait, not yet")]);
  const threadEnv = (thread) => ({ ...ATTENDED, GH_STUB_THREAD: JSON.stringify(thread) });
  const sarahThread = threadEnv([["sarah", "User", "Please move the switch."]]);
  for (const form of humanReplyForms) {
    const unapproved = decisionFor(bashCall(form, withBothVoices, { cwd: replyRepository }), sarahThread);
    assert.equal(unapproved.decision, "deny", form);
    assert.match(unapproved.reason, /answers @sarah/, form);
    assert.equal(decisionFor(bashCall(form, shownThenHeld, { cwd: replyRepository }), sarahThread).decision, "deny", form);
    const approved = decisionFor(bashCall(form, shownThenApproved, { cwd: replyRepository }), sarahThread);
    assert.equal(approved.decision, "allow", `${form}: ${approved.reason}`);
    assert.equal(decisionFor(bashCall(form, withBothVoices, { cwd: replyRepository }), threadEnv([["me", "User", `Finding.\n\n${footer}`]])).decision, "allow", form);
    assert.equal(decisionFor(bashCall(form, withBothVoices, { cwd: replyRepository }), threadEnv([["sarah", "User", `I disagree. ${footer}`]])).decision, "deny", form);
    assert.equal(decisionFor(bashCall(form, withBothVoices, { cwd: replyRepository }), threadEnv([["greptile-apps[bot]", "Bot", "Finding."], ["sarah", "User", "This is intended."]])).decision, "deny", form);
    assert.equal(decisionFor(bashCall(form, withBothVoices, { cwd: replyRepository }), threadEnv([["sarah", "User", "\u{1F916} *Agent-drafted on Sarah's behalf.*\n\nPlease move the switch."]])).decision, "allow", form);
    assert.equal(decisionFor(bashCall(form, withBothVoices, { cwd: replyRepository }), threadEnv([["sarah", "User", "\u{1F916} *Agent-drafted.*\n\nPlease move the switch."], ["sarah", "User", "Actually, keep it."]])).decision, "deny", form);
    assert.equal(decisionFor(bashCall(form, withBothVoices, { cwd: replyRepository })).decision, "allow", form);
    assert.match(decisionFor(bashCall(form, withBothVoices, { cwd: replyRepository }), { ...ATTENDED, GH_STUB_THREAD: "offline" }).reason, /could not be read \(error connecting/, form);
  }
  const draftLine = "Moved the switch above the video, so it stays visible.";
  const shownWithoutComment = writeTranscript([prompt("answer Sarah"), ...skillRun("writing-in-voice"), ...skillRun("writing-as-agent"), assistantText(`Draft:\n${draftLine}`), prompt("post it")]);
  const shownInDisplay = writeTranscript([prompt("answer Sarah"), ...skillRun("writing-in-voice"), ...skillRun("writing-as-agent"), toolUse("mcp__glimmervoid__display", { action: "show", elements: { quote: { type: "text", text: "@sarah: Please move the switch." }, draft: { type: "text", text: draftLine } } }), prompt("post it")]);
  const restReply = humanReplyForms[0];
  assert.match(decisionFor(bashCall(restReply, shownWithoutComment, { cwd: replyRepository }), sarahThread).reason, /first 60 characters of @sarah's latest comment/);
  assert.equal(decisionFor(bashCall(restReply, shownInDisplay, { cwd: replyRepository }), sarahThread).decision, "allow");
  const peerNudge = "Glimmervoid: the session that spawned you, or a sibling it spawned, sent a message. Run glimmervoid read and act on it.";
  const shownThenNudged = writeTranscript([prompt("answer Sarah"), ...skillRun("writing-in-voice"), ...skillRun("writing-as-agent"), toolUse("mcp__glimmervoid__display", { action: "show", elements: { quote: { type: "text", text: "@sarah: Please move the switch." }, draft: { type: "text", text: draftLine } } }), prompt(peerNudge), prompt("post it")]);
  assert.equal(decisionFor(bashCall(restReply, shownThenNudged, { cwd: replyRepository }), sarahThread).decision, "allow", "a Glimmervoid peer nudge is not the carbon unit's prompt");
  const shownThenWoken = writeTranscript([prompt("answer Sarah"), ...skillRun("writing-in-voice"), ...skillRun("writing-as-agent"), toolUse("mcp__glimmervoid__display", { action: "show", elements: { quote: { type: "text", text: "@sarah: Please move the switch." }, draft: { type: "text", text: draftLine } } }), prompt("Glimmervoid wake w1 (you set it at 09:00): check the PR"), prompt("post it")]);
  assert.equal(decisionFor(bashCall(restReply, shownThenWoken, { cwd: replyRepository }), sarahThread).decision, "allow", "a Glimmervoid wake is not the carbon unit's prompt");
  const approvedThenNudged = writeTranscript([prompt("answer Sarah"), ...skillRun("writing-in-voice"), ...skillRun("writing-as-agent"), toolUse("mcp__glimmervoid__display", { action: "show", elements: { quote: { type: "text", text: "@sarah: Please move the switch." }, draft: { type: "text", text: draftLine } } }), prompt("post it"), prompt(peerNudge)]);
  assert.match(decisionFor(bashCall(restReply, approvedThenNudged, { cwd: replyRepository }), sarahThread).reason, /answers @sarah/, "a go-ahead does not carry into a turn a Glimmervoid line started");
  const editForm = `gh api -X PATCH repos/o/r/pulls/comments/101 -F body=@${path.join(replyRepository, "human-reply.md")}`;
  assert.match(decisionFor(bashCall(editForm, withBothVoices, { cwd: replyRepository }), sarahThread).reason, /answers @sarah/);
  assert.equal(decisionFor(bashCall(editForm, withBothVoices, { cwd: replyRepository })).decision, "allow");
  const topLevel = (name, body) => {
    const bodyPath = path.join(replyRepository, `${name}.md`);
    fs.writeFileSync(bodyPath, `${body}\n\n${footer}\n`, "utf8");
    return `gh pr comment 7 --body-file ${bodyPath}`;
  };
  for (const [name, body, expected] of [
    ["mention", "@sarah the switch now sits above the video.", /answers @sarah/],
    ["italic-mention", "_@sarah_ the switch now sits above the video.", /answers @sarah/],
    ["quote", "> Please move the switch.\n\nIt sits above the video now.", /answers a quoted line/],
    ["anchor", "Covers https://github.com/o/r/pull/7#issuecomment-55: the switch moved.", /answers a link to a comment/],
  ]) {
    assert.match(decisionFor(bashCall(topLevel(name, body), withBothVoices, { cwd: replyRepository })).reason, expected, name);
  }
  for (const [name, body] of [
    ["info", "Screenshots of the new switch placement, light and dark, are in the PR body."],
    ["bot-mention", "@greptileai the finding is fixed in the latest push."],
    ["code-mention", "The `npm i @types/node` and `@sarah` handles in the fixture stay."],
    ["unknown-mention", "@copilot the finding is fixed in the latest push."],
  ]) {
    assert.equal(decisionFor(bashCall(topLevel(name, body), withBothVoices, { cwd: replyRepository })).decision, "allow", name);
  }
  const plainReply = path.join(replyRepository, "plain-reply.md");
  fs.writeFileSync(plainReply, "Moved the switch above the video.\n", "utf8");
  assert.equal(decisionFor({ ...bashCall(`gh api -X POST repos/o/r/pulls/7/comments/99/replies -F body=@${plainReply}`, withBothVoices, { cwd: replyRepository }), agent_id: "sub-1" }, sarahThread).decision, "deny");
  for (const variant of [
    `gh api -X POST https://api.github.com/repos/o/r/pulls/7/comments/99/replies -F body=@${path.join(replyRepository, "human-reply.md")}`,
    `gh api -X POST repos/o/r/pulls/7/comments -F in_reply_to=99 -F body=@${path.join(replyRepository, "human-reply.md")}`,
  ]) {
    assert.match(decisionFor(bashCall(variant, withBothVoices, { cwd: replyRepository }), sarahThread).reason, /answers @sarah/, variant);
  }
  const issueComment = `gh issue comment 7 --body-file ${path.join(replyRepository, "mention.md")}`;
  assert.match(decisionFor(bashCall(issueComment, withBothVoices, { cwd: replyRepository })).reason, /answers @sarah/);
  const suggestionThread = threadEnv([["sarah", "User", "```suggestion\nconst placement = 'top';\n```"]]);
  const bareDraftApproved = writeTranscript([prompt("answer Sarah"), ...skillRun("writing-in-voice"), ...skillRun("writing-as-agent"), assistantText(`Draft:\n${draftLine}`), prompt("post it")]);
  assert.equal(decisionFor(bashCall(restReply, bareDraftApproved, { cwd: replyRepository }), suggestionThread).decision, "deny");
  for (const [unresolvable, cause] of [
    [`gh api graphql -f query='mutation($b:String!){updatePullRequestReviewComment(input:{pullRequestReviewCommentId:"PRRC_101",body:$b}){pullRequestReviewComment{id}}}' -F b=@${path.join(replyRepository, "human-reply.md")}`, /edits a review comment through GraphQL/],
    [`gh api graphql -f query='mutation($b:String!){addPullRequestReviewComment(input:{pullRequestReviewId:"PRR_1",inReplyTo:"PRRC_99",body:$b}){comment{id}}}' -F b=@${path.join(replyRepository, "human-reply.md")}`, /addPullRequestReviewComment inReplyTo/],
    [`gh api -X POST 'repos/{owner}/{repo}/pulls/7/comments/99/replies' -F body=@${path.join(replyRepository, "human-reply.md")}`, /placeholder/],
  ]) {
    assert.match(decisionFor(bashCall(unresolvable, withBothVoices, { cwd: replyRepository })).reason, cause, unresolvable);
  }
  const foldedMechanism = reply(40, `\n<details><summary>How</summary>\n\n${"detail ".repeat(200)}\n</details>`);
  for (const form of [...replyForms(reply(60)), ...replyForms(foldedMechanism)]) {
    assert.equal(decisionFor(bashCall(form, withAgentVoice, { cwd: replyRepository })).decision, "allow", form);
  }
  removeAll(replyRepository);
});

test("a PR body over the reader word budget is denied, and folded or unreadable bodies pass", () => {
  const withVoice = writeTranscript([prompt("open a PR"), ...skillRun("writing-in-voice"), ...skillRun("opening-prs")]);
  const budgetRepository = makeRepository();
  const atRepository = { cwd: budgetRepository };
  const longBody = "word ".repeat(151);
  const shortBody = "word ".repeat(150);
  const overBudget = decisionFor(bashCall(`gh pr create --title t --body "${longBody}"`, withVoice, atRepository));
  assert.equal(overBudget.decision, "deny");
  assert.match(overBudget.reason, /151 reader words, over the 150-word budget/);
  assert.match(overBudget.reason, /<details>/);
  assert.equal(decisionFor(bashCall(`gh pr create --title t --body "${shortBody}"`, withVoice, atRepository)).decision, "allow");
  const foldedBody = `${shortBody}\n<!-- ${longBody} -->\n\`\`\`\n${longBody}\n\`\`\`\n<details><summary>For agents</summary>\n\n${longBody}\n</details>\n![shot](https://example.com/a.png) https://example.com/${"x/".repeat(40)}`;
  assert.equal(decisionFor(bashCall(`gh pr create --title t --body '${foldedBody}'`, withVoice, atRepository)).decision, "allow");
  fs.writeFileSync(path.join(budgetRepository, "long.md"), longBody, "utf8");
  assert.equal(decisionFor(bashCall("gh pr edit 7 --body-file long.md", withVoice, atRepository)).decision, "deny");
  assert.equal(decisionFor(bashCall("gh -R o/r pr edit 7 -F=long.md", withVoice, atRepository)).decision, "deny");
  assert.equal(decisionFor(bashCall(`gh pr create --title t --body-file - <<'BODY'\n${longBody}\nBODY`, withVoice, atRepository)).decision, "deny");
  for (const unreadableBody of ["gh pr edit 7 --body-file missing.md", "gh pr edit 7 --title t", "printf x | gh pr edit 7 --body-file -"]) {
    assert.equal(decisionFor(bashCall(unreadableBody, withVoice, atRepository)).decision, "allow", unreadableBody);
  }
  for (const inlineBody of ["gh pr edit 7 --body 'Fixed: `n<10` now holds'", "gh pr edit 7 --body 'The `count` check now rejects any value < `MAX`.'", 'cat notes.md | gh pr edit 7 --body-file - ; while read l; do echo $l; done < "$LIST"']) {
    const inlineDecision = decisionFor(bashCall(inlineBody, withVoice, atRepository));
    assert.equal(inlineDecision.decision, "allow", `${inlineBody}: ${inlineDecision.reason}`);
  }
  for (const unresolvedBody of ['gh pr edit 7 --body-file "$BODY_FILE"', "B=long.md; gh pr edit 7 --body-file $B", "gh pr create --title t --body-file - < $B", "gh pr edit 7 --body-file *.md", "gh pr edit 7 --body-file lon[g].md", "gh pr edit 7 --body-file {long,nothere}.md", `f=short.md\ncat > "$f" <<'B'\nok short\nB\nf=long.md\ngh pr edit 7 --body-file "$f"`]) {
    assert.match(decisionFor(bashCall(unresolvedBody, withVoice, atRepository)).reason, /cannot read it\. Write the file path literally/, unresolvedBody);
  }
  const shortBodyLines = "short body\n";
  for (const overBudgetForm of [
    `gh pr create --title t --body "$(cat <<'EOF'\n${longBody}\nEOF\n)"`,
    `gh api repos/o/r/pulls -f title=t -f body="${longBody}"`,
    `gh api -X PATCH repos/o/r/pulls/7 -F body=@${path.join(budgetRepository, "long.md")}`,
    `env gh pr create --title t --body "${longBody}"`,
    `command gh pr edit 7 --body "${longBody}"`,
    `gh pr create --title t -b"${longBody}"`,
    `gh pr edit 7 -F${path.join(budgetRepository, "long.md")}`,
    `gh pr create --title t --body '<details open><summary>s</summary>\n\n${longBody}\n</details>'`,
    `gh pr create --title t --body-file - <<'PR-BODY'\n${longBody}\nPR-BODY`,
    `gh pr create --title t --body-file - <<< "${longBody}"`,
    "gh pr create --title t --body-file - < long.md",
    `cat > fresh.md <<'NEW'\n${longBody}\nNEW\ngh pr edit 7 --body-file fresh.md`,
  ]) {
    assert.match(decisionFor(bashCall(overBudgetForm, withVoice, { ...atRepository, agent_id: "subagent" })).reason, /\d+ reader words, over the 150-word budget/, overBudgetForm);
  }
  for (const withinBudgetForm of [
    `git commit -F - <<'MSG'\n${longBody}\nMSG\ngh pr create --title t --body-file - <<'BODY'\n${shortBodyLines}BODY`,
    `cat > long.md <<'B'\n${shortBodyLines}B\ngh pr edit 7 --body-file long.md`,
    `f=fresh.md\ncat > "$f" <<'B'\n${shortBodyLines}B\ngh pr edit 7 --body-file "$f"`,
  ]) {
    const withinBudget = decisionFor(bashCall(withinBudgetForm, withVoice, { ...atRepository, agent_id: "subagent" }));
    assert.equal(withinBudget.decision, "allow", `${withinBudgetForm}: ${withinBudget.reason}`);
  }
  fs.mkdirSync(path.join(budgetRepository, ".github"));
  fs.writeFileSync(path.join(budgetRepository, ".github", "pull_request_template.md"), "<!-- Aim for 40 words or fewer. -->\n## Problem\n", "utf8");
  const repoBudget = decisionFor(bashCall(`gh pr create --title t --body "${"word ".repeat(41)}"`, withVoice, atRepository));
  assert.match(repoBudget.reason, /41 reader words, over the 40-word budget/);
  assert.equal(decisionFor(bashCall(`gh pr create -R o/r --title t --body "${"word ".repeat(41)}"`, withVoice, atRepository)).decision, "allow");
  assert.equal(decisionFor(bashCall(`gh pr create --title t --body "${longBody}"`, withVoice, { ...atRepository, agent_id: "subagent" })).decision, "deny");
  removeAll(budgetRepository);
});
