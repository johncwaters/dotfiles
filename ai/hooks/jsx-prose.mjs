import { parserFor } from "./syntax-parser.mjs";

const JSX_RE = /<\/|\/>/;
const PROSE_WITH_CODE_LOOKS_RE = new RegExp(String.raw`["'\x60]|\/[/*]|\belse\b|\bfor\b|\bwhile\b|\bcatch\b|=>`);

function parsedJsx(source) {
  try {
    return parserFor("Tsx")?.(source) ?? null;
  } catch {
    return null;
  }
}

export function withoutJsxProse(source) {
  const root = JSX_RE.test(source) ? parsedJsx(source) : null;
  if (!root) return source;
  let code = "";
  for (const proseNode of root.findAll({ rule: { kind: "jsx_text" } })) {
    const { start, end } = proseNode.range();
    const prose = source.slice(start.index, end.index);
    code += source.slice(code.length, start.index) + (PROSE_WITH_CODE_LOOKS_RE.test(prose) ? prose.replace(/[^\n]/g, " ") : prose);
  }
  return code + source.slice(code.length);
}
