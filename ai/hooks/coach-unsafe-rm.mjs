#!/usr/bin/env node
import { allow, denyPermissionRequest, readPayload } from "./hook-io.mjs";

const REWRITE = 'Claude Code needs approval for this command and nobody can answer its prompt here, so do not repeat it as it is. It asks when a removal may reach a root, home, or working folder, or when it cannot parse the command. For a removal, name the literal paths. A variable that is only at risk of being empty can stay when guarded, as in "${DIR:?}"/*; one set from a command such as $(pwd) cannot, so print its value first and then name that path. For anything else, split the command into plain steps. If it still needs approval, leave it and say so in your report.';

function isPromptNobodyCanAnswer({ agent_id: subagentId, permission_mode: permissionMode, tool_name: toolName }) {
  return Boolean(subagentId) && permissionMode === "bypassPermissions" && toolName === "Bash";
}

const payload = readPayload();
if (payload && isPromptNobodyCanAnswer(payload)) denyPermissionRequest(REWRITE);
allow();
