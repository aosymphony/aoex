# aoctl — the CLI surface spec

`cli.yaml` is the machine-readable projection of this family's clap
tree: every command at every level, every parameter with help, type,
default, env and possible values.

GENERATED — `aoctl gen-specs-cli` dumps the live clap tree. The
Rust source is the single definition; regenerate after any surface
change, exactly as with man pages. Editing it by hand is overwritten on
the next regeneration.

A command's TYPE (`type: workflow`) is the exception: clap cannot express
it, so it is defined here and carried through `build.rs` into
`WORKFLOW_VERBS`, which the generator stamps back.
