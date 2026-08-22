# aoctl — the rootless image

`Containerfile` is a real file carrying the same content as the Dockerfile
(a header says so), NOT a symlink: podman builds it on checkouts that do not
preserve symlinks, and the two categories may legitimately diverge. Build with:

    scripts/deploy.sh install podman
