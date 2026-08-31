# ao-aoex — developer entry points. See ../ao/LAYOUT-conventions.md.
# Kind: Executor — no docker target (Executor → no deploy), and no
# man/check-man: the aoex dispatcher parses argv by hand (kubectl-style),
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
	bash scripts/aoex.sh aoex test --skip mutation --skip catalog

unit-tests:        ## the #[cfg(test)] modules inside the crates
	bash scripts/aoex.sh aoex test unit

integration-tests: ## tests/*.rs — each its own crate, public API only
	bash scripts/aoex.sh aoex test integration

doc-tests:         ## the examples in the doc comments
	bash scripts/aoex.sh aoex test doc

mutation-tests:    ## does a test actually ASSERT? (cargo-mutants; slow)
	bash scripts/aoex.sh aoex test mutation

cli-tests:         ## the shell scenario suite (specs/test/cli/scenarios.tab)
	bash scripts/aoex.sh aoex test cli

catalog:           ## what is testable here, and what tests it
	bash scripts/aoex.sh aoex test catalog

gui-tests:         ## the GUI suite (gui/<app> workspaces)
	bash scripts/aoex.sh aoex test gui

deploy:            ## deploy by the host method, into $$AO_HOME (default /usr/local)
	bash scripts/aoex.sh aoex install host

undeploy:          ## remove the host deployment
	bash scripts/aoex.sh aoex uninstall host

verify:            ## check the host install: present, current, unmodified
	bash scripts/aoex.sh aoex verify host

deploy-docker:     ## build the container image (specs/deploy/docker)
	bash scripts/aoex.sh aoex install docker

examples:          ## run the shipped examples as smoke tests
	bash scripts/aoex.sh aoex example

man:               ## regenerate committed man pages from the clap tree
	bash scripts/aoex.sh aoex generate man

docs:         ## build the API docs into target/doc
	bash scripts/aoex.sh aoex generate docs

fmt:
	cargo fmt --all

clippy:
	cargo clippy --workspace --all-targets
