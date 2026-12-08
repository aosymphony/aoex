---
kind: reference
topic: ask
---

# Asking for the missing musts — `aoex --ask`

## What happens when a must parameter is missing

By default nothing waits: `aoex <family> <command>` without one of its musts is the command's own error — it names the parameter, exits 2 and runs nothing.
A script, a schedule, a workflow step and a pipe therefore never hang on a question.

With the dispatcher's own flag `--ask`, written before the family, the missing musts are asked for at the terminal:

```
$ aoex --ask user add global-account --email anna@example.com
aoex user add global-account: 1 must missing — enter it; ? = its help and the optional parameters; Ctrl-D = run nothing
--user — The login name (lower case: letters, digits, . _ @ -)
  --user: anna
aoex user add global-account --email anna@example.com --user anna
```

## The rules

- `--ask` stands before the family, with `-e`/`--elapsed` in any order; after the family a `--ask` is the family's own argument.
- The command's surface is read from the family binary itself (`aoex-<family> gen-specs-cli`, its live clap tree) — the same spec the GUI and the gates read.
- A must is missing when the line names neither the flag nor gives the positional, the flag has no default and the environment variable it reads (clap `env`, `AO_SESSION` for `--session`) is not set.
- No must missing: the line runs as typed, nothing is asked.
- Each missing must is asked for once, in the command's order: the positionals first, then the flags.
- An enumeration shows its choices (`(totp | webauthn | either)`) and takes only one of them.
- A secret — a parameter whose name holds password, passwd, passphrase, secret or token — is read without echo and shown as dots in the line.
- An empty answer is asked again; `?` shows the parameter's help and the optional parameters with their defaults (they are never asked for: left out, the default applies; give them on the command line).
- Ctrl-D (end of input) runs nothing: exit 2.
- When every must has its answer the whole line is shown on stderr and run; the command's exit code is aoex's.
- `--ask` needs a terminal on stdin and on stderr; without one it names the missing musts and exits 2 — nothing is asked and nothing runs.
- A family that does not describe its command line (no `gen-specs-cli`) is said once; the line runs as typed and the family's own error names what is missing.
- `--ask` is registered in the fleet parameter registry (`op/ao/specs/params/params-v2.yaml`, entry `ask`): kind bool, default false, never a must.

## In the GUI

The family GUI's Command line window (Commands › Command line) is the same question in a window: a typed line with a missing must opens the command's own form with what was typed filled in, the missing musts marked, the rest under "more options", the line as it will run above it; Run runs that line, Cancel puts it back (op/fgui `docs/md/gui-formatting-rules.md`, "The Command line window").

## The test

The scenario `ask` (`specs/test/cli/ask.sh`) drives the dispatcher in a pseudo-terminal (`script -qec`) against a stand-in family that describes one command: the answer completes the line, an enumeration refuses a value outside its choices, a secret is not echoed, Ctrl-D runs nothing, no terminal is an error naming the musts, a complete line runs without a question, and without `--ask` the stand-in's own error stands.
