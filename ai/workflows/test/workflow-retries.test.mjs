import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import readline from 'node:readline'
import { test } from 'node:test'
import { runWorkflow, workflowDirectory } from '../agy/host.mjs'

const workflowArgsByFileName = {
  'plan-challenge.js': { goal: 'Ship the fixture.', planText: '1. First step\n2. Second step\n', repoPath: '/repo', lanes: ['scale'] },
  'qa-swarm.js': { reviewCmd: 'git diff HEAD', repoPath: '/repo', context: 'fixture', changedFiles: ['src/file.js'], ruleLanes: { lanes: ['code', 'security'], filesByLane: { code: ['src/file.js'], security: ['src/file.js'] } } }
}

function runWorkflowWithFailingAgents(workflowFileName, workflowArgs) {
  const agentCalls = []
  const runtimeBindings = {
    phase: () => {},
    log: () => {},
    parallel: async (tasks) => Promise.all(tasks.map((task) => task())),
    agent: async (prompt, options) => {
      agentCalls.push({ prompt, options })
      return null
    }
  }
  return runWorkflow(workflowFileName, workflowArgs, runtimeBindings).then(() => agentCalls)
}

async function runWorkflowThroughAgyHost(workflowFileName, workflowArgs) {
  const hostProcess = spawn(process.execPath, [path.join(workflowDirectory, 'agy', 'host.mjs'), path.basename(workflowFileName, '.js')], { stdio: ['pipe', 'pipe', 'inherit'] })
  const hostExit = new Promise((resolve) => hostProcess.on('exit', resolve))
  hostProcess.stdin.write(`${JSON.stringify({ args: workflowArgs })}\n`)
  const agentRequests = []
  let doneMessage = null
  for await (const line of readline.createInterface({ input: hostProcess.stdout })) {
    const message = JSON.parse(line)
    if (message.op === 'done') doneMessage = message
    if (message.op !== 'agent') continue
    agentRequests.push(message)
    hostProcess.stdin.write(`${JSON.stringify({ id: message.id, ok: false })}\n`)
  }
  return { agentRequests, doneMessage, exitCode: await hostExit }
}

const workflowFileNames = fs.readdirSync(workflowDirectory).filter((fileName) => fileName.endsWith('.js'))

for (const workflowFileName of workflowFileNames) {
  test(`${workflowFileName} never resends an identical agent call when every agent fails`, async () => {
    const workflowArgs = workflowArgsByFileName[workflowFileName]
    assert.ok(workflowArgs, `${workflowFileName} has no fixture args in workflowArgsByFileName, so its retries go unchecked. Add one.`)
    const agentCalls = await runWorkflowWithFailingAgents(workflowFileName, workflowArgs)
    const agentCallKeys = agentCalls.map((agentCall) => JSON.stringify([agentCall.prompt, agentCall.options]))
    assert.ok(agentCalls.length > 0)
    assert.equal(new Set(agentCallKeys).size, agentCallKeys.length)
  })
}

const claudeWorkflowSource = fs.readFileSync(path.join(workflowDirectory, 'agy', 'claude-workflow.py'), 'utf8')
const agyModelMapMatch = claudeWorkflowSource.match(/AGY_MODEL_BY_CLAUDE_TIER\s*=\s*\{([\s\S]*?)\}/)
const mappedAgyModels = new Set([...(agyModelMapMatch?.[1] ?? '').matchAll(/"([^"]+)"\s*:/g)].map((match) => match[1]))

for (const workflowFileName of workflowFileNames) {
  test(`${workflowFileName} sends agy the same agent calls through the host channel and still returns`, async () => {
    const workflowArgs = workflowArgsByFileName[workflowFileName]
    const inProcessCalls = await runWorkflowWithFailingAgents(workflowFileName, workflowArgs)
    const { agentRequests, doneMessage, exitCode } = await runWorkflowThroughAgyHost(workflowFileName, workflowArgs)
    assert.equal(exitCode, 0)
    assert.ok(doneMessage, 'the host exited without sending done, so agy would report the workflow as failed')
    const hostCallKeys = agentRequests.map((request) => JSON.stringify([request.prompt, request.agentType, request.schema, request.model])).sort()
    const inProcessCallKeys = inProcessCalls.map((agentCall) => JSON.stringify([agentCall.prompt, agentCall.options?.agentType ?? null, agentCall.options?.schema ?? null, agentCall.options?.model ?? null])).sort()
    assert.deepEqual(hostCallKeys, inProcessCallKeys)
    for (const request of agentRequests) {
      if (request.model !== null) {
        assert.ok(mappedAgyModels.has(request.model), `${workflowFileName} pinned unmapped agy model ${request.model}`)
      }
    }
  })
}

test('a new retryAttemptId changes only the plan-challenge retry prompts', async () => {
  const baseWorkflowArgs = workflowArgsByFileName['plan-challenge.js']
  const firstRunCalls = await runWorkflowWithFailingAgents('plan-challenge.js', baseWorkflowArgs)
  const secondRunCalls = await runWorkflowWithFailingAgents('plan-challenge.js', { ...baseWorkflowArgs, retryAttemptId: 'second attempt' })
  const firstRunPrompts = firstRunCalls.map((agentCall) => agentCall.prompt)
  const secondRunPrompts = secondRunCalls.map((agentCall) => agentCall.prompt)

  assert.equal(firstRunPrompts.length, 4)
  assert.deepEqual(secondRunPrompts.slice(0, 2), firstRunPrompts.slice(0, 2))
  for (let retryIndex = 2; retryIndex < 4; retryIndex += 1) {
    assert.notEqual(secondRunPrompts[retryIndex], firstRunPrompts[retryIndex])
  }
})

test('claude-workflow.py bounds every agy lane with with_budget and falls back cleanly without deadlocking', async () => {
  const claudeWorkflowPath = path.join(workflowDirectory, 'agy', 'claude-workflow.py')
  const hostPath = path.join(workflowDirectory, 'agy', 'host.mjs')
  const pythonHarness = `
import ast, asyncio, json, sys

script_path, host_path, mode = sys.argv[1], sys.argv[2], sys.argv[3]
source = open(script_path).read().replace('os.path.expanduser("~/.claude/workflows/agy/host.mjs")', repr(host_path))

class FakeBudgetExceeded(Exception):
    pass

budget_seconds = []
logs = []

async def fake_agent(prompt, schema=None, type_name=None, model=None):
    if mode == "fallback-timeout":
        raise asyncio.TimeoutError()
    return None

async def fake_with_budget(factory, max_seconds=None):
    budget_seconds.append(max_seconds)
    raise FakeBudgetExceeded("timed out")

workflow_globals = {
    "__name__": "__main__",
    "args": {"workflow": "plan-challenge", "args": {"goal": "Ship.", "planText": "1. Step\\n", "repoPath": "/repo", "lanes": ["scale"]}},
    "agent": fake_agent,
    "phase": lambda name: None,
    "log": lambda text: logs.append(text),
}
if mode == "with-budget":
    workflow_globals["with_budget"] = fake_with_budget
    workflow_globals["BudgetExceeded"] = FakeBudgetExceeded

code = compile(source, script_path, "exec", flags=ast.PyCF_ALLOW_TOP_LEVEL_AWAIT)
async def main():
    coro = eval(code, workflow_globals)
    if coro is not None:
        await coro
asyncio.run(main())
print(json.dumps({"budget_seconds": budget_seconds, "logs": logs}))
`
  const runMode = (mode) => new Promise((resolve, reject) => {
    const child = spawn('python3', ['-c', pythonHarness, claudeWorkflowPath, hostPath, mode], { stdio: ['ignore', 'pipe', 'pipe'] })
    let stdout = ''
    let stderr = ''
    child.stdout.on('data', (chunk) => { stdout += chunk })
    child.stderr.on('data', (chunk) => { stderr += chunk })
    child.on('error', reject)
    child.on('close', (code) => resolve({ code, stdout, stderr }))
  })

  const withBudgetRun = await runMode('with-budget')
  assert.equal(withBudgetRun.code, 0, withBudgetRun.stderr)
  const withBudgetSummary = JSON.parse(withBudgetRun.stdout.trim().split('\n').at(-1))
  assert.ok(withBudgetSummary.budget_seconds.length >= 2)
  assert.ok(withBudgetSummary.budget_seconds.every((seconds) => seconds === 1800))
  assert.ok(withBudgetSummary.logs.some((line) => /timed out after 1800s/.test(line)))

  const fallbackRun = await runMode('fallback-timeout')
  assert.equal(fallbackRun.code, 0, fallbackRun.stderr)
  const fallbackSummary = JSON.parse(fallbackRun.stdout.trim().split('\n').at(-1))
  assert.ok(fallbackSummary.logs.some((line) => /timed out after 1800s/.test(line)))
})

test('qa-swarm working-tree prompt requires timeout-wrapped commands and forbids untimed tail pipes', async () => {
  const workingTreeCalls = await runWorkflowWithFailingAgents('qa-swarm.js', {
    ...workflowArgsByFileName['qa-swarm.js'],
    reviewCmd: 'git diff HEAD 974f5015bf125022fe199e6fca39041a5fb7b8a4'
  })
  assert.ok(workingTreeCalls.length > 0)
  for (const call of workingTreeCalls) {
    assert.match(call.prompt, /with timeout \(never untimed tail pipes/)
  }
})
