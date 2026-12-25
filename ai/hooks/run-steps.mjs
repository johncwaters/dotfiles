import { yamlLinesOf } from "./config-comments.mjs";

const RUN_KEY_RE = /^(?<lead> *(?:- +)*)(?<quote>["']?)run\k<quote> *:(?=[ \t]|$)[ \t]*(?:[&!]\S*(?:[ \t]+|$))*/;
const FLOW_MAPPING_RE = /^ *(?:- +)*(?:[\w-]+ *: +)?\{/;
const FLOW_RUN_RE = /[{,] *(?<quote>["']?)run\k<quote> *: +(?<value>"(?:\\.|[^"\\])*"|'(?:''|[^'])*'|[^,}]*)/;
const DOUBLE_QUOTED_RE = /^"((?:\\[^]|[^"\\])*)"/;
const SINGLE_QUOTED_RE = /^'((?:''|[^'])*)'/;
const NESTED_NODE_RE = /^\s*(?:- |[\w."'-]+ *:(?:\s|$))/;
const MOST_BLANK_LINES_BEFORE_VALUE = 20;
const CONTROL_BY_ESCAPE = { n: "\n", t: "\t" };

const isBlank = (line) => line.trim() === "";
const indentOf = (line) => line.search(/\S/);

function indentedLinesBelow(lines, keyIndex, keyColumn) {
  const below = [];
  for (let index = keyIndex + 1; index < lines.length; index += 1) {
    const { line } = lines[index];
    if (!isBlank(line) && indentOf(line) <= keyColumn) break;
    below.push(line);
  }
  return below;
}

function foldedText(lines) {
  const baseIndent = indentOf(lines.find((line) => !isBlank(line)) ?? "");
  return lines.map((line) => {
    if (isBlank(line)) return "\n";
    return indentOf(line) > baseIndent ? `\n${line}\n` : `${line.trim()} `;
  }).join("");
}

function decodedScalar(text) {
  const [, doubleQuoted] = DOUBLE_QUOTED_RE.exec(text) ?? [];
  if (doubleQuoted !== undefined) return doubleQuoted.replace(/\\([^])/g, (_, escaped) => CONTROL_BY_ESCAPE[escaped] ?? escaped);
  const [, singleQuoted] = SINGLE_QUOTED_RE.exec(text) ?? [];
  if (singleQuoted !== undefined) return singleQuoted.replaceAll("''", "'");
  return text.replace(/(?:^|\s)#[^]*$/, "");
}

function flowStepOf(line) {
  const value = FLOW_MAPPING_RE.test(line) ? FLOW_RUN_RE.exec(line)?.groups.value : undefined;
  return value === undefined ? null : { command: decodedScalar(value), lineCount: 1 };
}

function isNestedNodeBelow(lines, keyIndex) {
  const below = lines.slice(keyIndex + 1, keyIndex + 1 + MOST_BLANK_LINES_BEFORE_VALUE).find(({ line }) => !isBlank(line));
  return below === undefined || NESTED_NODE_RE.test(below.line);
}

function stepAt(lines, keyIndex) {
  const { line, scalarHeader } = lines[keyIndex];
  if (scalarHeader !== null) return null;
  const key = RUN_KEY_RE.exec(line);
  if (!key) return flowStepOf(line);
  const value = line.slice(key[0].length).trim();
  const hasNoInlineValue = value === "" || value.startsWith("#");
  if (hasNoInlineValue && isNestedNodeBelow(lines, keyIndex)) return null;
  const below = indentedLinesBelow(lines, keyIndex, key.groups.lead.length);
  const lineCount = below.length + 1;
  if (value.startsWith("|")) return { command: below.join("\n"), lineCount };
  if (value.startsWith(">")) return { command: foldedText(below), lineCount };
  const wrappedLines = [hasNoInlineValue ? "" : value, ...below].map((wrappedLine) => wrappedLine.trim());
  return { command: decodedScalar(foldedText(wrappedLines).trim()), lineCount };
}

export function runStepsIn(source) {
  const lines = yamlLinesOf(source.replaceAll("\r\n", "\n"));
  const commands = [];
  let nextUnreadIndex = 0;
  for (let index = 0; index < lines.length; index += 1) {
    if (index < nextUnreadIndex) continue;
    const step = stepAt(lines, index);
    if (step === null) continue;
    commands.push(step.command);
    nextUnreadIndex = index + step.lineCount;
  }
  return commands;
}
