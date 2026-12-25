export function nestedInFrames(entries, isFrame) {
  let innermostFrame = null;
  return entries.toSorted((left, right) => left.start - right.start || right.end - left.end).map((entry) => {
    while (innermostFrame && innermostFrame.end <= entry.start) innermostFrame = innermostFrame.outerFrame;
    const nested = { ...entry, outerFrame: innermostFrame };
    if (isFrame(nested)) innermostFrame = nested;
    return nested;
  });
}

export function framesAround(entry) {
  const frames = [];
  for (let frame = entry.outerFrame; frame; frame = frame.outerFrame) frames.push(frame);
  return frames;
}

export function entryOf(node) {
  const { start, end } = node.range();
  return { node, id: node.id(), kind: node.kind(), start: start.index, end: end.index, line: start.line + 1 };
}
