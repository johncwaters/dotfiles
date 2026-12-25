const CATCH_OPENER_RE = /\s*(?:\bon\s+[\w.<>]+\s*(?=\{)|(?:\bon\s+[\w.<>]+\s+)?\bcatch\b\s*)/y;
const MAX_CATCH_BINDING_LENGTH = 500;
const EMPTY_BODY = String.raw`\{(?:\s|;|\breturn\b)*\}`;
const ARROW_HANDLER = String.raw`(?:async\s*)?(?:\([^()]*\)(?:\s*:[^=]{0,80})?|[\w$]+)\s*=>\s*(?:${EMPTY_BODY}|undefined\b|void\s+0\b)`;
const FUNCTION_HANDLER = String.raw`(?:async\s+)?function\b[^(){}]*\([^()]*\)\s*(?::[^{]{0,80})?${EMPTY_BODY}`;
const CATCH_CALL_OPENER = String.raw`\.catch\s*(?:\?\.\s*)?(?:<[^()]{0,80}>\s*)?\(\s*(?:\(\s*){0,3}`;
const CATCH_CALL_CLOSER = String.raw`(?:\s*\)(?:\s*as\b[^;{}]{0,80}?)?){0,3}\s*,?\s*\)`;
const EMPTY_PROMISE_CATCH_RE = new RegExp(`${CATCH_CALL_OPENER}(?:${ARROW_HANDLER}|${FUNCTION_HANDLER}|noop\\b)${CATCH_CALL_CLOSER}`, "g");
const EMPTY_BLOCK_RE = /\s*\{[\s;]*\}/y;

function matchEndAt(pattern, code, offset) {
  pattern.lastIndex = offset;
  return pattern.test(code) ? pattern.lastIndex : null;
}

function bindingEndAt(code, offset) {
  if (code[offset] !== "(") return offset;
  let depth = 0;
  const scanEnd = Math.min(code.length, offset + MAX_CATCH_BINDING_LENGTH);
  for (let index = offset; index < scanEnd; index++) {
    if (code[index] === "(") depth++;
    if (code[index] === ")") depth--;
    if (depth === 0) return index + 1;
  }
  return null;
}

function catchOffsetOfEmptyHandler(code, tryBlockEnd) {
  const openerEnd = matchEndAt(CATCH_OPENER_RE, code, tryBlockEnd);
  const bindingEnd = openerEnd === null ? null : bindingEndAt(code, openerEnd);
  const isEmpty = bindingEnd !== null && matchEndAt(EMPTY_BLOCK_RE, code, bindingEnd) !== null;
  return isEmpty ? openerEnd - 1 : null;
}

function emptyCatchBlockOffsetsOf(code) {
  const openBlocks = [];
  const found = [];
  for (const { 0: token, index } of code.matchAll(/(?<![\w$.])(?:try|do)\s*\{|\{|\}/g)) {
    if (token !== "}") {
      openBlocks.push(token !== "{");
      continue;
    }
    const catchOffset = openBlocks.pop() ? catchOffsetOfEmptyHandler(code, index + 1) : null;
    if (catchOffset !== null) found.push(catchOffset);
  }
  return found;
}

export function emptyCatchOffsetsOf(code) {
  const promiseCatchOffsets = [...code.matchAll(EMPTY_PROMISE_CATCH_RE)].map(({ 0: handlerCall, index }) => index + handlerCall.indexOf("catch"));
  return [...emptyCatchBlockOffsetsOf(code), ...promiseCatchOffsets].sort((left, right) => left - right);
}
