# aoex — the CLI surface and the workflows

What `aoex` itself can do, declared two ways:

| dir | holds | consumed by |
|---|---|---|
| `cli/` | the full CLI surface spec | the router, the agent-mode dump, `check-wf-templates` |
| `wf/` | workflow templates | `scripts/aoex.sh run`, wfen |

Both are GENERATED or hand-authored data, never scripts.
