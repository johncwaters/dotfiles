#!/usr/bin/env node
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { runGit } from "./git-probes.mjs";
import { emitSessionStartText, readPayload } from "./hook-io.mjs";
import { readBoundedRegularFile, realPathOrGiven } from "./instruction-files.mjs";
import { claudeProjectsDirectory, isMemoryNote, JUDGE_BRIEF, judgeNotes, linkedNoteNames, MEMORY_INDEX_NAME, rulesFor } from "./memory-judge.mjs";

const JUDGEMENT_LIMIT_MS = 180000;
const NOTES_PER_JUDGEMENT = 10;
const MAX_SILENT_JUDGEMENTS_IN_A_ROW = 2;
const SHARED_MEMORY_VERSION = 1;
const DAYS_AN_ARCHIVED_NOTE_IS_SHOWN = 7;
const MAX_PRINTED_NOTES = 8;
const MAX_PRINTED_LENGTH = 200;
const MAX_FOLDERS_SEARCHED = 20000;
const ARCHIVED_VERDICTS = new Set(["CONTRADICTS", "DUPLICATE", "STALE"]);
const OPERATOR_GUIDANCE_RE = /^\s*type:\s*(?:feedback|user)\s*$/m;
const SHELL_SAFE_NOTE_NAME_RE = /^[\w.-]+\.md$/;
const ARCHIVE_TARGET_RE = /^([\w-]+)\/([0-9a-f]{16}-[\w.-]+\.md)$/;

const stateHome = path.isAbsolute(process.env.XDG_STATE_HOME ?? "") ? process.env.XDG_STATE_HOME : path.join(os.homedir(), ".local", "state");
const auditDirectory = path.join(stateHome, "dotfiles", "memory-audit");
const archiveDirectory = path.join(stateHome, "dotfiles", "memory-archive");
const sharedMemoryPath = path.join(os.homedir(), ".glimmervoid", "memory.json");

function hashOf(text) {
  return createHash("sha256").update(text).digest("hex").slice(0, 16);
}

function slugOf(directory) {
  return directory.replace(/[^A-Za-z0-9]/g, "-");
}

function readJsonOr(filePath, fallback) {
  try {
    return JSON.parse(fs.readFileSync(filePath, "utf8"));
  } catch {
    return fallback;
  }
}

function replaceFile(filePath, text) {
  const realFilePath = realPathOrGiven(filePath);
  fs.mkdirSync(path.dirname(realFilePath), { recursive: true });
  const stagedPath = `${realFilePath}.${process.pid}`;
  fs.writeFileSync(stagedPath, text, { mode: 0o600 });
  fs.renameSync(stagedPath, realFilePath);
}

function saveJson(filePath, value) {
  replaceFile(filePath, `${JSON.stringify(value, null, 2)}\n`);
}

function auditRowsPath(projectSlug) {
  return path.join(auditDirectory, `${projectSlug}.json`);
}

function archiveRecordPath(projectSlug, archiveKey) {
  return path.join(archiveDirectory, projectSlug, `${archiveKey}.json`);
}

function archiveKeyOf({ name, fileText }) {
  return `${hashOf(fileText)}-${name}`;
}

function isRestored(projectSlug, note) {
  return note.path !== null && Boolean(readJsonOr(archiveRecordPath(projectSlug, archiveKeyOf(note)), null)?.restoredAt);
}

function childFolders(directory) {
  try {
    return fs.readdirSync(directory, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map(({ name }) => path.join(directory, name));
  } catch {
    return [];
  }
}

function projectRootOf(projectSlug) {
  const pending = ["/"];
  for (let searchedCount = 0; pending.length > 0 && searchedCount < MAX_FOLDERS_SEARCHED; searchedCount += 1) {
    const directory = pending.pop();
    if (slugOf(directory) === projectSlug) return directory;
    pending.push(...childFolders(directory).filter((child) => projectSlug === slugOf(child) || projectSlug.startsWith(`${slugOf(child)}-`)));
  }
  return null;
}

function indexLinesIn(memoryFolder) {
  return (readBoundedRegularFile(path.join(memoryFolder, MEMORY_INDEX_NAME), 0) ?? "").split("\n");
}

function savedNotesOf(projectSlug) {
  const memoryFolder = path.join(claudeProjectsDirectory(), projectSlug, "memory");
  const indexLines = indexLinesIn(memoryFolder);
  const noteFiles = fs.readdirSync(memoryFolder)
    .map((name) => ({ name, path: path.join(memoryFolder, name) }))
    .filter((noteFile) => isMemoryNote(noteFile.path))
    .map((noteFile) => ({ ...noteFile, fileText: readBoundedRegularFile(noteFile.path, 0) }));
  const notes = noteFiles.filter(({ fileText }) => fileText !== null).map((noteFile) => {
    const linesAboutNote = indexLines.filter((line) => linkedNoteNames(line).includes(noteFile.name));
    return { ...noteFile, text: [noteFile.fileText, ...linesAboutNote].join("\n") };
  });
  const noteNames = new Set(noteFiles.map(({ name }) => name));
  const unlinkedLines = indexLines.filter((line) => line.trim() && !line.startsWith("#") && !linkedNoteNames(line).some((name) => noteNames.has(name)));
  if (unlinkedLines.length > 0) notes.push({ name: MEMORY_INDEX_NAME, path: null, text: unlinkedLines.join("\n") });
  return { projectSlug, projectRoot: null, notes, unreadableCount: noteFiles.filter(({ fileText }) => fileText === null).length };
}

function sharedMemory() {
  if (!fs.existsSync(sharedMemoryPath)) return { entries: [], unreadableCount: 0 };
  const { version, entries } = readJsonOr(sharedMemoryPath, {}) ?? {};
  if (version === SHARED_MEMORY_VERSION && Array.isArray(entries)) return { entries, unreadableCount: 0 };
  process.stderr.write(`memory audit: ${sharedMemoryPath} is not version ${SHARED_MEMORY_VERSION}, so shared notes were not audited\n`);
  return { entries: [], unreadableCount: 1 };
}

function projectsWithNotes(sharedEntries) {
  const memoryOwners = childFolders(claudeProjectsDirectory()).filter((folder) => fs.existsSync(path.join(folder, "memory"))).map((folder) => path.basename(folder));
  const projectsBySlug = new Map(memoryOwners.map((projectSlug) => [projectSlug, savedNotesOf(projectSlug)]));
  for (const { key, projectPath, text } of sharedEntries) {
    const projectSlug = slugOf(projectPath);
    const project = projectsBySlug.get(projectSlug) ?? { projectSlug, notes: [], unreadableCount: 0 };
    project.projectRoot = projectPath;
    project.notes.push({ name: `shared:${key}`, path: null, text });
    projectsBySlug.set(projectSlug, project);
  }
  return [...projectsBySlug.values()].filter(({ notes, unreadableCount }) => notes.length + unreadableCount > 0);
}

function archiveNote(projectSlug, note, judgement) {
  if (readBoundedRegularFile(note.path, 0) !== note.fileText || isRestored(projectSlug, note)) return false;
  const memoryFolder = path.dirname(note.path);
  const isOnlyAboutNote = (line) => linkedNoteNames(line).includes(note.name) && linkedNoteNames(line).every((name) => name === note.name);
  const indexLines = indexLinesIn(memoryFolder).filter(isOnlyAboutNote);
  const { verdict, reason } = judgement;
  saveJson(archiveRecordPath(projectSlug, archiveKeyOf(note)), { name: note.name, fileText: note.fileText, indexLines, verdict, reason, archivedAt: new Date().toISOString() });
  fs.rmSync(note.path);
  if (indexLines.length > 0) replaceFile(path.join(memoryFolder, MEMORY_INDEX_NAME), indexLinesIn(memoryFolder).filter((line) => !isOnlyAboutNote(line)).join("\n"));
  return true;
}

function flattened(text) {
  return String(text ?? "").replace(/\s+/g, " ").trim();
}

function isProvenDuplicate({ name, rule, duplicateOf }, liveNotes, rules) {
  if (duplicateOf) return duplicateOf !== name && liveNotes.some((note) => note.name === duplicateOf);
  return flattened(rule) !== "" && rules.some(({ text }) => flattened(text).includes(flattened(rule)));
}

function settledJudgement(judgement, confirmation) {
  if (!judgement || !ARCHIVED_VERDICTS.has(judgement.verdict)) return judgement;
  if (!confirmation) return undefined;
  if (judgement.verdict === "CONTRADICTS" && confirmation.verdict === "OPERATOR_CONFLICT") return confirmation;
  return confirmation.verdict === judgement.verdict ? judgement : { ...judgement, verdict: "KEEP" };
}

function judgedTwice(batch, liveNotes, rules) {
  const judged = (notes) => judgeNotes({ notes, otherNotes: liveNotes.filter((note) => !notes.includes(note)), rules, timeoutMs: JUDGEMENT_LIMIT_MS });
  const judgementOf = (judgements, note) => judgements.find(({ name }) => name === note.name);
  const judgements = judged(batch);
  if (judgements === null) return null;
  const flaggedNotes = batch.filter((note) => ARCHIVED_VERDICTS.has(judgementOf(judgements, note)?.verdict));
  const confirmations = flaggedNotes.length === 0 ? [] : judged(flaggedNotes);
  if (confirmations === null) return null;
  return batch
    .map((note) => ({ note, judgement: settledJudgement(judgementOf(judgements, note), judgementOf(confirmations, note)) }))
    .filter(({ judgement }) => judgement);
}

function verdictToRecord(note, judgement, liveNotes, rules) {
  if (judgement.verdict === "DUPLICATE" && !isProvenDuplicate(judgement, liveNotes, rules)) return "KEEP";
  const isOperatorGuidance = note.path !== null && OPERATOR_GUIDANCE_RE.test(note.fileText);
  return isOperatorGuidance && judgement.verdict === "CONTRADICTS" ? "OPERATOR_CONFLICT" : judgement.verdict;
}

function canArchive(note, verdict) {
  return ARCHIVED_VERDICTS.has(verdict) && note.path !== null && SHELL_SAFE_NOTE_NAME_RE.test(note.name) && !OPERATOR_GUIDANCE_RE.test(note.fileText);
}

function auditProject({ projectSlug, projectRoot, notes, unreadableCount }, judgeHealth) {
  const rules = rulesFor(projectRoot ?? projectRootOf(projectSlug));
  const rulesHash = hashOf([JUDGE_BRIEF, ...rules.map(({ text }) => text)].join("\n"));
  const earlierRows = readJsonOr(auditRowsPath(projectSlug), {});
  const isSettled = (note) => isRestored(projectSlug, note) || (earlierRows[note.name]?.textHash === hashOf(note.text) && earlierRows[note.name].rulesHash === rulesHash);
  const auditRows = Object.fromEntries(notes.filter(({ name }) => earlierRows[name]).map(({ name }) => [name, earlierRows[name]]));
  const unsettledNotes = notes.filter((note) => !isSettled(note));
  let liveNotes = notes;
  let answeredCount = 0;
  for (let batchStart = 0; batchStart < unsettledNotes.length && judgeHealth.silentCount < MAX_SILENT_JUDGEMENTS_IN_A_ROW; batchStart += NOTES_PER_JUDGEMENT) {
    const settled = judgedTwice(unsettledNotes.slice(batchStart, batchStart + NOTES_PER_JUDGEMENT), liveNotes, rules);
    judgeHealth.silentCount = settled === null ? judgeHealth.silentCount + 1 : 0;
    answeredCount += settled?.length ?? 0;
    for (const { note, judgement } of settled ?? []) {
      const verdict = verdictToRecord(note, judgement, liveNotes, rules);
      delete auditRows[note.name];
      if (canArchive(note, verdict)) {
        if (archiveNote(projectSlug, note, { ...judgement, verdict })) liveNotes = liveNotes.filter((liveNote) => liveNote !== note);
        continue;
      }
      auditRows[note.name] = { textHash: hashOf(note.text), rulesHash, verdict, rule: judgement.rule, reason: judgement.reason };
    }
    saveJson(auditRowsPath(projectSlug), auditRows);
  }
  return { archivedCount: notes.length - liveNotes.length, unansweredCount: unreadableCount + unsettledNotes.length - answeredCount };
}

function runAudit() {
  const judgeHealth = { silentCount: 0 };
  const { entries, unreadableCount } = sharedMemory();
  const outcomes = projectsWithNotes(entries).map((project) => auditProject(project, judgeHealth));
  const totalOf = (countName) => outcomes.reduce((total, outcome) => total + outcome[countName], 0);
  const unansweredCount = unreadableCount + totalOf("unansweredCount");
  process.stdout.write(`archived ${totalOf("archivedCount")}, unanswered ${unansweredCount}\n`);
  return unansweredCount > 0 ? 3 : 0;
}

function restoreNote(target) {
  const [, projectSlug, archiveKey] = ARCHIVE_TARGET_RE.exec(String(target)) ?? [];
  const recordPath = projectSlug ? archiveRecordPath(projectSlug, archiveKey) : null;
  const record = recordPath ? readJsonOr(recordPath, null) : null;
  if (!record || record.restoredAt) throw new Error(`no archived note ${target}`);
  const memoryFolder = path.join(claudeProjectsDirectory(), projectSlug, "memory");
  const notePath = path.join(memoryFolder, record.name);
  if (fs.existsSync(notePath)) throw new Error(`${notePath} exists, so nothing was restored`);
  replaceFile(notePath, record.fileText);
  const presentLines = indexLinesIn(memoryFolder);
  const missingLines = record.indexLines.filter((line) => !presentLines.includes(line));
  if (missingLines.length > 0) replaceFile(path.join(memoryFolder, MEMORY_INDEX_NAME), `${[presentLines.join("\n").trimEnd(), ...missingLines].filter(Boolean).join("\n")}\n`);
  saveJson(recordPath, { ...record, restoredAt: new Date().toISOString() });
  process.stdout.write(`restored ${notePath}\n`);
  return 0;
}

function memoryProjectOf(directory) {
  const gitProbe = runGit(directory, ["rev-parse", "--path-format=absolute", "--git-common-dir"], { timeout: 2000 });
  const commonDirectory = gitProbe.status === 0 ? gitProbe.stdout.trim() : "";
  return path.isAbsolute(commonDirectory) ? path.dirname(commonDirectory) : directory;
}

function printable(text) {
  const flatText = flattened(String(text ?? "").replace(/\p{Cc}/gu, " ")).replaceAll("`", "'");
  return flatText.length > MAX_PRINTED_LENGTH ? `${flatText.slice(0, MAX_PRINTED_LENGTH)}...` : flatText;
}

function recentArchiveKeys(projectSlug) {
  const shownSinceMs = Date.now() - DAYS_AN_ARCHIVED_NOTE_IS_SHOWN * 24 * 60 * 60 * 1000;
  const projectArchive = path.join(archiveDirectory, projectSlug);
  if (!fs.existsSync(projectArchive)) return [];
  return fs.readdirSync(projectArchive)
    .map((fileName) => ({ archiveKey: path.basename(fileName, ".json"), record: readJsonOr(path.join(projectArchive, fileName), null) }))
    .filter(({ archiveKey, record }) => ARCHIVE_TARGET_RE.test(`${projectSlug}/${archiveKey}`) && record && !record.restoredAt && Date.parse(record.archivedAt) >= shownSinceMs);
}

function remindersFor(projectSlug) {
  const auditRows = Object.entries(readJsonOr(auditRowsPath(projectSlug), {}));
  const conflicts = auditRows.filter(([, { verdict }]) => verdict === "OPERATOR_CONFLICT")
    .map(([noteName, { rule }]) => `\`${printable(noteName)}\` records the carbon unit's own words against a rule: "${printable(rule)}". Ask which one holds, then change the note or the rule.`);
  const doubted = auditRows.filter(([, { verdict }]) => ARCHIVED_VERDICTS.has(verdict))
    .map(([noteName, { verdict, reason }]) => `\`${printable(noteName)}\` (${verdict}): ${printable(reason)} Check it, and remove it if that holds; a \`shared:\` note goes through the Glimmervoid memory tool.`);
  const archived = recentArchiveKeys(projectSlug)
    .map(({ archiveKey, record }) => `\`${printable(record.name)}\` was archived (${record.verdict}): ${printable(record.reason)} Put back: node ~/.claude/hooks/audit-memory.mjs restore ${projectSlug}/${archiveKey}`);
  return [...conflicts, ...doubted, ...archived];
}

function remind(payload) {
  if (payload?.hook_event_name !== "SessionStart" || !path.isAbsolute(payload.cwd ?? "")) return;
  const projectSlug = slugOf(memoryProjectOf(payload.cwd));
  const reminders = remindersFor(projectSlug);
  if (reminders.length === 0) return;
  const hiddenCount = Math.max(0, reminders.length - MAX_PRINTED_NOTES);
  const hiddenLine = hiddenCount > 0 ? [`${hiddenCount} more: ${auditRowsPath(projectSlug)} and ${path.join(archiveDirectory, projectSlug)}`] : [];
  emitSessionStartText(["Memory audit of this project (the rules win over memory):", ...reminders.slice(0, MAX_PRINTED_NOTES), ...hiddenLine].join("\n"), payload.agent);
}

const [action, target] = process.argv.slice(2).filter((argument) => !argument.startsWith("--agent="));
if (action === "run") process.exitCode = runAudit();
if (action === "restore") process.exitCode = restoreNote(target);
if (action === undefined) remind(readPayload());
