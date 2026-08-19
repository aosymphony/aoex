# ao-aoctl — developer entry points. See ../ao/LAYOUT-conventions.md.
# Kind: Executor — no docker target (Executor → no deploy), and no
# man/check-man: the aoctl dispatcher parses argv by hand (kubectl-style),
# so there is no clap command tree to render via clap_mangen.
.PHONY: help build tests unit-tests integration-tests doc-tests \
mutation-tests cli-tests catalog gui-tests deploy undeploy deploy-docker \
examples man fmt clippy

help:              ## list the targets
	@grep -hE '^[a-z][a-z0-9-]*:.*##' $(MAKEFILE_LIST) \
	  | sed -e 's/:[^#]*##/	/' | sort | expand -t 20

build:        ## cargo build the workspace
	cargo build --workspace

tests:             ## the five TEST suites; catalog + mutants are opt-in
	bash tests/test.sh --skip mutants --skip catalog

unit-tests:        ## the #[cfg(test)] modules inside the crates
	bash tests/test.sh unit

integration-tests: ## tests/*.rs — each its own crate, public API only
	bash tests/test.sh integration

doc-tests:         ## the examples in the doc comments
	bash tests/test.sh doc

mutation-tests:    ## does a test actually ASSERT? (cargo-mutants; slow)
	bash tests/test.sh mutants

cli-tests:         ## the shell scenario suite (tests/cli/scenarios.tab)
	bash tests/test.sh cli

catalog:           ## what is testable here, and what tests it
	bash tests/test.sh catalog

gui-tests:         ## the GUI suite (tests/gui/run-all.sh)
	bash tests/test.sh gui

deploy:            ## deploy by the host method, into $$AO_HOME (default /usr/local)
	./deploy/deploy.sh install

undeploy:          ## remove the host deployment
	./deploy/deploy.sh uninstall

verify:            ## check the host install: present, current, unmodified
	./deploy/deploy.sh verify

deploy-docker:     ## build the container image (deploy/docker)
	./deploy/deploy.sh install docker

examples:          ## run the shipped examples as smoke tests
	bash examples/run-all.sh

man:               ## regenerate committed man pages from the clap tree
	./scripts/admin/gen-man.sh

fmt:
	cargo fmt --all

clippy:
	cargo clippy --workspace --all-targets
