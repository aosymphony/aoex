---
area: history
kind: guide
topic: history
---

# Family executor — History

*What History holds for Family executor (`aoex`): the runs of its commands that left their environment, with everything that belongs to them. History is read only; a run comes back by copy.*

## What goes to History

- A finished run of a `aoex` command from Live, Test or Example, when it ended more than 90 days ago (`AO_FGUI_HISTORY_DAYS`; 0 = never).
- A finished run moved by hand: Runs ▸ ⋯ ▸ to history.
- With the run, everything that belongs to it:
  - its child runs;
  - the engine's journal of it: its steps, their outputs, its results, its lineage, its events;
  - a copy of its messages;
  - its own result files (a report, a log): files under `$AO_DATA` of at most 256 MiB that no run still listed names.
- A historized run keeps its id and its number; neither is given again.

## What stays where it is

- What the commands made: directories, files larger than 256 MiB, and anything a run that is still listed names too; a historized run's record keeps the path.
- The definitions: commands, schedules, plans, providers, settings.
- The documentation (it has no run history).

## Where to read it

- History ▸ Runs: every historized run, its number, its environment, when and by whom it was historized.
- History ▸ Results: the results that went to History with their runs.
- A historized run's steps, graph, Gantt, lineage and workload open as for a run in an environment.

## Bringing a run back

- History ▸ Runs ▸ ⋯ ▸ restore copies the run and its child runs into its environment as new runs with new numbers.
- History keeps its record; the copy names it (`restored_from`).

## Related

- The environments and History: ao-fgui `docs/md/environments.md` §5.
