# Gate sub-agents with a Claude Code hook

## Overview

This guide adds a Claude Code hook that runs spawnck before Claude Code starts a sub-agent.
If the machine is busy or under critical pressure, Claude Code blocks the spawn and tells the model why.

## Before you start

- Install spawnck and check that `spawnck --version` works in a new terminal.
- Know where your Claude Code settings live: `~/.claude/settings.json` for every project, or a project's `.claude/settings.json` for one.

## Add the hook

1. Open your settings file.
2. Add this `PreToolUse` hook, merging it into any `hooks` you already have:

   ```json
   {
     "hooks": {
       "PreToolUse": [
         {
           "matcher": "Task|Agent",
           "hooks": [
             { "type": "command", "command": "spawnck check --profile agents --needs mem=1G --lease 30s --hook claude" }
           ]
         }
       ]
     }
   }
   ```

3. Raise `mem=1G` if your sub-agents run builds or tests that need more.
4. Optional: to also gate scripted workflows, which start many sub-agents at once, set the matcher to `"Task|Agent|Workflow"`.
5. Restart Claude Code so it loads the hook.

`Agent` is the sub-agent tool in current Claude Code, and `Task` is its name in older versions.

## Test the hook

Run the hook command by hand, the way Claude Code runs it:

```sh
echo '{}' | spawnck check --profile agents --needs mem=1G --lease 30s --hook claude; echo "exit $?"
```

Exit 0 means a spawn would go ahead; exit 2 means it would be blocked, with the reason on stderr.

## What happens on each verdict

| Verdict | Hook exit | Claude Code |
| --- | --- | --- |
| go | 0 | The spawn goes ahead. |
| wait | 2 | The spawn is blocked. The model reads the reason on stderr, for example `spawnck: wait (mem available 2.8G < warn 4G). The machine is busy; spawn fewer sub-agents or retry in a minute.` |
| deny | 2 | The spawn is blocked, with advice to work without sub-agents for now. |
| bad config or internal error | 64 or 70 | The spawn goes ahead and you see a hook error notice. spawnck fails open, so a broken install never stops your agent. |

`--needs mem=1G --lease 30s` reserves 1 GB for each sub-agent for 30 seconds, so several sub-agents that start at the same moment can't all claim the same free memory.
A lease without `--needs` reserves nothing.
The hook can't release its lease early, because the model never sees the lease id; it ends on its own after 30 seconds.
The hook reads and discards the tool call JSON that Claude Code sends on stdin, and stops reading once stdin has been idle for 200 ms.

## See also

- [Output and leases](../docs/output.md): exit codes and how leases behave.
- [Configuration](../docs/configuration.md): the `agents` profile and its thresholds.
- [MCP server](../docs/mcp.md): let the agent ask spawnck itself, instead of a hook deciding for it.
