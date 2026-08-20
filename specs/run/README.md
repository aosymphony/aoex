# aoctl — the CLI surface, workflows and cards

What `aoctl` itself can do, declared three ways:

| dir | holds | consumed by |
|---|---|---|
| `cli/` | the full CLI surface spec | the router, the agent-mode dump, `check-wf-templates` |
| `wf/` | workflow templates | `scripts/run.sh`, wfty/wfen |
| `card/` | self-service cards | the catalog (ao-fndn), the self-service surface (ao-ssrv) |

All three are GENERATED or hand-authored data, never scripts.
