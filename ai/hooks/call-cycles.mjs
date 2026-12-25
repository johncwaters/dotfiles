function reachableFrom(startId, targetIdsByCaller) {
  const reached = new Set();
  const pending = [...(targetIdsByCaller.get(startId) ?? [])];
  while (pending.length > 0) {
    const nextId = pending.pop();
    if (reached.has(nextId)) continue;
    reached.add(nextId);
    pending.push(...(targetIdsByCaller.get(nextId) ?? []));
  }
  return reached;
}

function messageOf(callerName, targetName) {
  const cycle = callerName === targetName ? `${callerName} calls itself` : `${callerName} calls ${targetName}, which calls back into ${callerName}`;
  return `${cycle}; use a loop with an explicit stack`;
}

export function callsInCycles(calls, labelById) {
  const targetIdsByCaller = new Map([...Map.groupBy(calls, ({ callerId }) => callerId)].map(([callerId, callerCalls]) => [callerId, callerCalls.map(({ targetId }) => targetId)]));
  const reachedByTarget = new Map();
  return calls.filter(({ callerId, targetId }) => {
    if (!reachedByTarget.has(targetId)) reachedByTarget.set(targetId, reachableFrom(targetId, targetIdsByCaller));
    return callerId === targetId || reachedByTarget.get(targetId).has(callerId);
  }).map(({ callerId, targetId, line }) => ({ line, message: messageOf(labelById.get(callerId), labelById.get(targetId)) }));
}
