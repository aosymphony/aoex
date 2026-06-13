# aoctl — the AO family executor: the dependency-free `aoctl <verb>` dispatcher.
# A minimal CLI image, handy as an "AO toolbox" base to layer the per-verb
# aoctl-<verb> plugin binaries onto. ao-aoctl is an Executor (see
# ao/LAYOUT-conventions.md "Deploy by Kind") — the dispatcher only.

# ── Build stage ──────────────────────────────────────────────────
FROM rust:1.96-bookworm AS builder
WORKDIR /build
COPY . .
# Standalone build: cross-repo deps resolve from their git tags (the
# gitignored .cargo/[patch] is excluded via .dockerignore).
RUN --mount=type=secret,id=git_token \
    if [ -s /run/secrets/git_token ]; then git config --global url."https://x-access-token:$(cat /run/secrets/git_token)@github.com/".insteadOf "https://github.com/"; fi && \
    export CARGO_NET_GIT_FETCH_WITH_CLI=true && cargo build --release -p aoctl

# ── Runtime stage ────────────────────────────────────────────────
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /build/target/release/aoctl /usr/local/bin/
RUN useradd -m -s /bin/bash ao
USER ao
ENTRYPOINT ["aoctl"]
CMD ["--help"]
