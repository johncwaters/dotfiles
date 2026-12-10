## How this run differs from the rubric texts

Any rubric texts below were written for another runner, with a server, MCP tools and helper commands this run lacks. Apply their standards and replace their tools like this:

- Record results in files under the audit directory instead of tool calls: findings in `findings/<id>.json`, proofs in `pocs/<finding id>/`, notes in `notes.md`. A call such as `create_finding`, `update_finding`, `submit_evidence` or `validate_finding` becomes an edit to the matching finding file; `propose_threat` becomes one `findings/T<n>.json` file in the shape the threat-model job gives; `add_note`, `record_precondition`, `link_findings` and `report_blocker` become entries in `notes.md`; `get_finding` and `find_similar` become reading `findings/`; `finish_job` becomes your closing summary. Any other tool they name maps the same way: write what it would have recorded into the nearest of these files.
- Read code in the target repository path with your file and shell tools. Start local services from that checkout yourself, bound to 127.0.0.1.
- Finish with a closing summary: what you did, the files you wrote, the commands you ran with the lines of output that matter, and what is left.
