function groupedIds(calls, fromKey, toKey) {
  return new Map([...Map.groupBy(calls, (call) => call[fromKey])].map(([id, group]) => [id, group.map((call) => call[toKey])]));
}

function finishOrderOf(targetIdsByCaller) {
  const seenIds = new Set();
  const finishedIds = [];
  for (const startId of targetIdsByCaller.keys()) {
    const pending = [{ id: startId, isFinished: false }];
    while (pending.length > 0) {
      const { id, isFinished } = pending.pop();
      if (isFinished) finishedIds.push(id);
      if (isFinished || seenIds.has(id)) continue;
      seenIds.add(id);
      pending.push({ id, isFinished: true });
      for (const targetId of targetIdsByCaller.get(id) ?? []) pending.push({ id: targetId, isFinished: false });
    }
  }
  return finishedIds;
}

function circleByFunctionId(calls) {
  const callerIdsByTarget = groupedIds(calls, "targetId", "callerId");
  const circleById = new Map();
  for (const rootId of finishOrderOf(groupedIds(calls, "callerId", "targetId")).reverse()) {
    const pending = [rootId];
    while (pending.length > 0) {
      const id = pending.pop();
      if (circleById.has(id)) continue;
      circleById.set(id, rootId);
      for (const callerId of callerIdsByTarget.get(id) ?? []) pending.push(callerId);
    }
  }
  return circleById;
}

function messageOf(callerName, targetName) {
  const cycle = callerName === targetName ? `${callerName} calls itself` : `${callerName} calls ${targetName}, which calls back into ${callerName}`;
  return `${cycle}; use a loop with an explicit stack`;
}

export function callsInCycles(calls, labelById) {
  const circleById = circleByFunctionId(calls);
  return calls.filter(({ callerId, targetId }) => circleById.get(callerId) === circleById.get(targetId))
    .map(({ callerId, targetId, line }) => ({ line, message: messageOf(labelById.get(callerId), labelById.get(targetId)) }));
}
