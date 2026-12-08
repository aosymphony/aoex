# aoex — the CLI scenario suite

`scenarios.tab` is the table: one row per scenario, with its tier
(single command, or a journey). `scripts/aoex.sh aoex test cli all` executes them, one sandbox
each, reporting by name — exit 77 from a case means SKIP.

The cases are shell scripts over `common.sh`: a copy of the built `aoex` alone on PATH,
an estate of the case's own (`AO_HOME`, `AO_DATA` under `CASE_TMP`) and a plugin directory
of stand-in family binaries (tier `-fake`) — the cases test the dispatcher, never a real
family, engine or estate.

| scenario | commands |
|---|---|
| `plugins` | `list plugins`, `plugin path` |
| `keygen` | `keygen` |
| `estate-verbs` | `install`, `uninstall`, `update`, `verify` |
| `translate` | `translate` |
| `ask` | `--ask` — the missing musts asked for in a pseudo-terminal (`script -qec`), the error without one, the family's own error without `--ask` |
| `policy-router` | `set policy`, `get policy` — the router's own commands, tested here once for every family, through the dispatcher against the real moni, prot and sens (skips when one is not built) |
