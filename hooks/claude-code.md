# Claude Code hook

This hook runs spawnck before Claude Code starts a sub-agent.
If the machine is busy or under critical pressure, Claude Code blocks the spawn and tells the model why.

Add this to `~/.claude/settings.json`, or to a project's `.claude/settings.json`:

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

`Agent` is the sub-agent tool in current Claude Code, and `Task` is its name in older versions.
To also gate scripted workflows, which start many sub-agents at once, use `"Task|Agent|Workflow"`.

## What happens on each verdict

| Verdict | Hook exit | Claude Code |
| --- | --- | --- |
| go | 0 | The spawn goes ahead. |
| wait | 2 | The spawn is blocked. The model reads the reason on stderr, for example `spawnck: wait (mem available 2.8G). The machine is busy; spawn fewer sub-agents or retry in a minute.` |
| deny | 2 | The spawn is blocked, with advice to work without sub-agents for now. |
| bad config or internal error | 64 or 70 | The spawn goes ahead and you see a hook error notice. spawnck fails open, so a broken install never stops your agent. |

`--needs mem=1G --lease 30s` reserves 1 GB for each sub-agent for 30 seconds, so several sub-agents that start at the same moment can't all claim the same free memory.
A lease without `--needs` reserves nothing.
Raise `mem=1G` if your sub-agents run builds or tests that need more.
The hook reads and discards the tool call JSON that Claude Code sends on stdin, and stops reading once stdin has been idle for 200 ms.

## Try it without Claude Code

```sh
echo '{}' | spawnck check --profile agents --needs mem=1G --lease 30s --hook claude; echo "exit $?"
```
