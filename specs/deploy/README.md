# aoctl — deployment content, per category

One directory per deployment category, holding CONTENT ONLY — a
Dockerfile, manifests, a chart, unit files. **No scripts.** The verbs live
in one entry point:

    scripts/deploy.sh <install|uninstall|verify> <category>

The categories are exclusive alternatives: host; docker OR podman; k8s OR
helm OR operator. `scripts/deploy.sh --list` shows which this family
ships and which verbs each supports.
