const SCALAR_INDICATOR_RE = /[|>](?:[+-]?\d?|\d[+-])[ \t]*(?:#.*)?$/;
const SCALAR_LEAD_RE = /^ *(?:- +)*/;
const SCALAR_PROPERTIES_RE = /^(?:[!&]\S*\s+|---\s+)*$/;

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
