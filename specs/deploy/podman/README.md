# aoctl — the rootless image

`Containerfile` is a symlink to the Dockerfile — podman consumes it
unchanged, so the two categories never drift. Build with:

    scripts/deploy.sh install podman
