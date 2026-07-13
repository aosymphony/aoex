# ao-aoctl — developer entry points. See ../ao/LAYOUT-conventions.md.
# Kind: Executor — no docker target (Executor → no deploy), and no
# man/check-man: the aoctl dispatcher parses argv by hand (kubectl-style),
# so there is no clap command tree to render via clap_mangen.
.PHONY: build test install examples fmt clippy

build:        ## cargo build the workspace
	cargo build --workspace

test:         ## run unit + integration tests
	cargo test --workspace

install:      ## install the aoctl binary into $$PREFIX (default /usr/local)
	./scripts/admin/install.sh

examples:     ## run the example scripts as smoke tests
	@for f in examples/*.sh; do echo "== $$f =="; bash "$$f"; done

fmt:
	cargo fmt --all

clippy:
	cargo clippy --workspace --all-targets
