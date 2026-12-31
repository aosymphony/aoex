# aoex — deployment content, per category

One directory per deployment category, holding CONTENT ONLY — a
Dockerfile, manifests, a chart, unit files. **No scripts.** The commands live
in one entry point:

    scripts/aoex.sh <install|uninstall|verify> <category>

The categories are exclusive alternatives: host; docker OR podman; k8s OR
helm OR operator. `scripts/aoex.sh list category` shows which this family
ships and which commands each supports.
