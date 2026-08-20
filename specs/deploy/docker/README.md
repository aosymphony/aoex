# aoctl — the container image

`Dockerfile` builds the image; `docker-compose.run.yaml` runs it as a
one-shot with subcommand args. Content only — build it with:

    scripts/deploy.sh install docker

Building an image is not an install, so there is no uninstall: drop the
layers with `docker image rm`.
