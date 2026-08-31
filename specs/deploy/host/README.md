# aoctl — the host method

`repo.conf` carries this family's parameters for the shared host
drivers in `ao-ao/deploy/host` — FAMILY, the binaries to install, the man
dir, and `INSTALL_STEPS` (the components a host install lays down).

host is the only category with COMPONENTS — bin, man, docs, scripts,
specs, test, examples, owner, units — each separately installable:

    scripts/deploy.sh install host bin docs

A component needing bespoke handling here gets its own
`<verb>-<component>.sh`, which the driver prefers over the shared one.
