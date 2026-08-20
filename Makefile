# ao-aoctl — developer entry points. See ../ao/LAYOUT-conventions.md.
# Kind: Executor — no docker target (Executor → no deploy), and no
# man/check-man: the aoctl dispatcher parses argv by hand (kubectl-style),
# so there is no clap command tree to render via clap_mangen.
.PHONY: help build tests unit-tests integration-tests doc-tests \
mutation-tests cli-tests catalog gui-tests deploy undeploy deploy-docker \
examples man fmt clippy docs

help:              ## list the targets
	@grep -hE '^[a-z][a-z0-9-]*:.*##' $(MAKEFILE_LIST) \
	  | sed -e 's/:[^#]*##/	/' | sort | expand -t 20

build:        ## cargo build the workspace
	cargo build --workspace

tests:             ## the five TEST suites; catalog + mutants are opt-in
	bash scripts/test.sh --skip mutants --skip catalog

unit-tests:        ## the #[cfg(test)] modules inside the crates
	bash scripts/test.sh unit

integration-tests: ## tests/*.rs — each its own crate, public API only
	bash scripts/test.sh integration

doc-tests:         ## the examples in the doc comments
	bash scripts/test.sh doc

mutation-tests:    ## does a test actually ASSERT? (cargo-mutants; slow)
	bash scripts/test.sh mutants

cli-tests:         ## the shell scenario suite (specs/test/cli/scenarios.tab)
	bash scripts/test.sh cli

catalog:           ## what is testable here, and what tests it
	bash scripts/test.sh catalog

gui-tests:         ## the GUI suite (specs/test/gui/run-all.sh)
	bash scripts/test.sh gui

deploy:            ## deploy by the host method, into $$AO_HOME (default /usr/local)
	./scripts/deploy.sh install host

undeploy:          ## remove the host deployment
	./scripts/deploy.sh uninstall host

verify:            ## check the host install: present, current, unmodified
	./scripts/deploy.sh verify host

deploy-docker:     ## build the container image (specs/deploy/docker)
	./scripts/deploy.sh install docker

examples:          ## run the shipped examples as smoke tests
	bash examples/run-all.sh

man:               ## regenerate committed man pages from the clap tree
	./scripts/deploy.sh generate man

docs:         ## build the API docs into target/doc
	./scripts/deploy.sh generate docs

fmt:
	cargo fmt --all

clippy:
	cargo clippy --workspace --all-targets
