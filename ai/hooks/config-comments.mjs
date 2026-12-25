import path from "node:path";

const END_OF_TEXT = "(?![^])";
const DOUBLE_QUOTED = String.raw`"(?:\\[^]|[^"\\\n])*"`;
const SINGLE_QUOTED = String.raw`'[^'\n]*'`;
const HASH_COMMENT = String.raw`(?<comment>(?<!\S)#[^\n]*)`;
const VERSION_OF_PINNED_HASH = String.raw`\b[0-9a-f]{40,64}["']?[ \t]+#[ \t]*(?:frozen: |tag=|pin@|ratchet:\S+@)?v?\d[\w.+-]*(?=[ \t]*(?:\n|${END_OF_TEXT}))`;
const TARGET_HELP = String.raw`(?<=(?:^|\n)[\w.%/ -]{1,200}:[^\n#]{0,500})##[^\n]*`;
const LINE_START_HASH = String.raw`(?<comment>(?<=(?:^|\n)[ \t]*)#[^\n]*)`;
const WRAPPED_YAML_STRING = String.raw`(?<=(?:[:?-]\s|[[{,])\s*)(?:"(?:\\[^]|[^"\\])*"|'(?:[^']|'')*')`;
const ESCAPED_SINGLE_QUOTED = String.raw`'(?:\\[^]|[^'\\\n])*'`;
const TOML_BLOCK = String.raw`"""[^]*?(?:"""|${END_OF_TEXT})|'''[^]*?(?:'''|${END_OF_TEXT})`;
const SLASH_COMMENT = String.raw`(?<comment>(?<![\w:"'])\/\/[^\n]*|\/\*[^]*?(?:\*\/|${END_OF_TEXT}))`;
const STYLE_URL = String.raw`\burl\([^)\n]*\)`;
const SCALAR_INDICATOR_RE = /[|>](?:[+-]?\d?|\d[+-])[ \t]*(?:#.*)?$/;
const SCALAR_LEAD_RE = /^ *(?:- +)*/;
const SCALAR_PROPERTIES_RE = /^(?:[!&]\S*\s+|---\s+)*$/;
const HEREDOC_OPENING_RE = /(?<!<)<<-?["']?(?<endWord>[A-Za-z_]\w*)/g;
export const DOCKERFILE_NAME_RE = /^(?:dockerfile|containerfile)(?:\.[\w-]+)?$|\.dockerfile$/i;
export const MAKEFILE_NAME_RE = /^(?:gnu)?makefile$|\.mk$/i;

function commentLanguage(tokens) {
  return { codeToken: new RegExp(tokens.join("|"), "g"), quotedToken: null, quote: null };
}

const YAML = commentLanguage([VERSION_OF_PINNED_HASH, HASH_COMMENT, WRAPPED_YAML_STRING, `(?<!\\w)${DOUBLE_QUOTED}`, `(?<!\\w)${SINGLE_QUOTED}`]);
const TOML = commentLanguage([TOML_BLOCK, String.raw`(?<comment>#[^\n]*)`, DOUBLE_QUOTED, SINGLE_QUOTED]);
const MAKE = commentLanguage([TARGET_HELP, String.raw`\\#`, HASH_COMMENT, DOUBLE_QUOTED, SINGLE_QUOTED]);
const DOCKER = commentLanguage([LINE_START_HASH]);
const IGNORE_FILE = commentLanguage([String.raw`(?<comment>(?<=^|\n)#[^\n]*)`]);
const JSONC = commentLanguage([DOUBLE_QUOTED, ESCAPED_SINGLE_QUOTED, SLASH_COMMENT]);
const NESTED_STYLE = commentLanguage([STYLE_URL, DOUBLE_QUOTED, SINGLE_QUOTED, SLASH_COMMENT]);

const LANGUAGE_BY_NAME_PATTERN = [
  [/\.ya?ml$/, YAML],
  [/\.toml$/, TOML],
  [MAKEFILE_NAME_RE, MAKE],
  [DOCKERFILE_NAME_RE, DOCKER],
  [/^\.\w*ignore$|\.dockerignore$/, IGNORE_FILE],
  [/(?:\.jsonc|\.json5|^[jt]sconfig(?:\.[\w-]+)*\.json)$/, JSONC],
  [/\.(?:scss|less)$/, NESTED_STYLE],
];

export function configCommentLanguageOf(filePath) {
  const name = path.basename(String(filePath)).toLowerCase();
  return LANGUAGE_BY_NAME_PATTERN.find(([pattern]) => pattern.test(name))?.[1] ?? null;
}

function blockScalarIndentOf(line) {
  const indicatorIndex = line.search(SCALAR_INDICATOR_RE);
  if (indicatorIndex === -1) return null;
  const [lead] = SCALAR_LEAD_RE.exec(line);
  const key = line.slice(lead.length, indicatorIndex);
  if (/(?:^|\s)#/.test(key) || /[^:\s]$/.test(key)) return null;
  if (!SCALAR_PROPERTIES_RE.test(key)) return lead.length;
  return lead.includes("-") ? lead.lastIndexOf("-") : lead.length - 1;
}

export function yamlLinesOf(source) {
  let scalarHeader = null;
  let scalarIndent = null;
  return source.split("\n").map((line) => {
    const isInScalar = scalarIndent !== null && (line.trim() === "" || line.search(/\S/) > scalarIndent);
    if (isInScalar) return { line, scalarHeader };
    scalarIndent = blockScalarIndentOf(line);
    scalarHeader = line;
    return { line, scalarHeader: null };
  });
}

function withoutBlockScalars(source) {
  return yamlLinesOf(source).map(({ line, scalarHeader }) => (scalarHeader === null ? line : " ".repeat(line.length))).join("\n");
}

function withoutHeredocs(source) {
  const lines = source.split("\n");
  const lastIndexByLine = new Map(lines.map((line, lineIndex) => [line.trim(), lineIndex]));
  const awaitedEndWords = [];
  let nextEndWord = 0;
  return lines.map((line, lineIndex) => {
    if (nextEndWord < awaitedEndWords.length) {
      if (line.trim() === awaitedEndWords[nextEndWord]) nextEndWord += 1;
      return " ".repeat(line.length);
    }
    if (line.trimStart().startsWith("#")) return line;
    for (const { groups } of line.matchAll(HEREDOC_OPENING_RE)) {
      if (lastIndexByLine.get(groups.endWord) > lineIndex) awaitedEndWords.push(groups.endWord);
    }
    return line;
  }).join("\n");
}

const EMBEDDED_TEXT_REMOVER_BY_LANGUAGE = new Map([[YAML, withoutBlockScalars], [DOCKER, withoutHeredocs]]);

export function withoutEmbeddedText(source, language) {
  const text = source.replaceAll("\r\n", "\n");
  return EMBEDDED_TEXT_REMOVER_BY_LANGUAGE.get(language)?.(text) ?? text;
}
