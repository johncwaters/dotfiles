import asyncio
import json
import os

HOST_PATH = os.path.expanduser("~/.claude/workflows/agy/host.mjs")
HOST_LINE_LIMIT_BYTES = 64 * 1024 * 1024
LANE_TIMEOUT_SECONDS = 30 * 60
_WORKFLOW_GLOBALS = globals()
AGY_MODEL_BY_CLAUDE_TIER = {
    "haiku": "flash_lite",
    "sonnet": "flash",
    "opus": "pro",
    "fable": "pro",
    "flash_lite": "flash_lite",
    "flash": "flash",
    "pro": "pro",
    "inherit": "inherit",
}


def resolve_lane_model(requested_model):
    if not isinstance(requested_model, str) or not requested_model:
        return "inherit"
    mapped_model = AGY_MODEL_BY_CLAUDE_TIER.get(requested_model)
    if mapped_model is not None:
        return mapped_model
    log(f"unmapped workflow model {requested_model!r}; falling back to inherit")
    return "inherit"


async def send_to_host(host, message):
    host.stdin.write((json.dumps(message) + "\n").encode())
    await host.stdin.drain()


async def run_lane_with_timeout(request: dict[str, object], lane_type: str, lane_model: str) -> object:
    run_agent = _WORKFLOW_GLOBALS["agent"]
    run_with_budget = _WORKFLOW_GLOBALS.get("with_budget")
    schema = request.get("schema") or {"type": "string"}
    if run_with_budget is not None:
        return await run_with_budget(
            lambda: run_agent(request["prompt"], schema=schema, type_name=lane_type, model=lane_model),
            max_seconds=LANE_TIMEOUT_SECONDS,
        )
    return await asyncio.wait_for(
        run_agent(request["prompt"], schema=schema, type_name=lane_type, model=lane_model),
        timeout=LANE_TIMEOUT_SECONDS,
    )


async def answer_agent_request(host, request):
    lane_type = request.get("agentType") or "self"
    lane_model = resolve_lane_model(request.get("model"))
    write_log = _WORKFLOW_GLOBALS["log"]
    try:
        budget_exceeded_error = _WORKFLOW_GLOBALS.get("BudgetExceeded") or asyncio.TimeoutError
        lane_result = await run_lane_with_timeout(request, lane_type, lane_model)
    except (budget_exceeded_error, asyncio.TimeoutError):
        write_log(f"{lane_type} agent timed out after {LANE_TIMEOUT_SECONDS}s")
        await send_to_host(host, {"id": request["id"], "ok": False})
        return
    except Exception as lane_failure:
        write_log(f"{lane_type} agent failed: {lane_failure}")
        await send_to_host(host, {"id": request["id"], "ok": False})
        return
    await send_to_host(host, {"id": request["id"], "ok": True, "value": lane_result})


host = await asyncio.create_subprocess_exec(
    "node", HOST_PATH, args["workflow"],
    stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE, limit=HOST_LINE_LIMIT_BYTES,
)
pending_answers = []
workflow_result = None
has_finished = False
try:
    await send_to_host(host, {"args": args.get("args") or {}})
    async for line in host.stdout:
        message = json.loads(line)
        if message["op"] == "agent":
            pending_answers.append(asyncio.ensure_future(answer_agent_request(host, message)))
            continue
        if message["op"] == "phase":
            phase(message["name"])
            continue
        if message["op"] == "log":
            log(message["text"])
            continue
        if message["op"] == "done":
            workflow_result = message["value"]
            has_finished = True
    host_exit_code = await host.wait()
finally:
    for answer in pending_answers:
        answer.cancel()
    if host.returncode is None:
        host.kill()
if host_exit_code != 0 or not has_finished:
    raise RuntimeError(f"{args['workflow']} host exited {host_exit_code} without a result")
print(json.dumps(workflow_result))
