# cewl-rs: spiders a site and makes a wordlist from it.
# Run `make` (or `make help`) to list targets.

CARGO ?= cargo
PYTHON ?= python3
NAME := cewl-rs
ASSETS := target/assets

# Set TARGET (e.g. x86_64-unknown-linux-musl) to build and package a static
# binary for that target instead of the host one.
TARGET ?=
TARGET_DIR := $(or $(CARGO_TARGET_DIR),target)
ifeq ($(TARGET),)
BIN := $(TARGET_DIR)/release/$(NAME)
TARGET_FLAG :=
else
BIN := $(TARGET_DIR)/$(TARGET)/release/$(NAME)
TARGET_FLAG := --target $(TARGET)
endif

.DEFAULT_GOAL := help
.PHONY: help build install test e2e fmt fmt-check lint check coverage compare bench media assets deb rpm clean

help: ## Show this help
	@grep -E '^[a-zA-Z0-9_-]+:.*?## .*$$' $(MAKEFILE_LIST) \
		| sort \
		| awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[36m%-12s\033[0m %s\n", $$1, $$2}'

build: ## Build the release binary (TARGET=... for a static one)
	$(CARGO) build --release --locked $(TARGET_FLAG)

install: ## Install the binary into ~/.cargo/bin
	$(CARGO) install --path . --locked

test: ## Run the unit, integration and e2e tests
	$(CARGO) test --locked

e2e: ## Run only the end to end tests against the built binary
	$(CARGO) test --locked --test e2e

fmt: ## Format the code
	$(CARGO) fmt --all

fmt-check: ## Check the formatting without changing anything
	$(CARGO) fmt --all -- --check

lint: ## Run clippy, denying warnings
	$(CARGO) clippy --all-targets --locked -- -D warnings

check: fmt-check lint test ## Run everything CI runs (fmt, clippy, tests)

coverage: ## Line coverage (needs cargo-llvm-cov)
	$(CARGO) llvm-cov --locked

compare: build ## Compare the wordlists with CeWL, if it's installed
	scripts/compare.sh $(BIN)
	$(CARGO) test --locked --test e2e -- --ignored

bench: build ## Compare speed and memory with the original
	scripts/benchmark.sh $(BIN)

media: build ## Record the screenshots and videos (pip install -r docs/media/requirements.txt)
	CEWL_BIN=$(BIN) $(PYTHON) docs/media/record.py docs/media/tapes/*.tape

assets: build ## Generate the man page and shell completions
	mkdir -p $(ASSETS)
	$(BIN) --man > $(ASSETS)/$(NAME).1
	$(BIN) --completions bash > $(ASSETS)/$(NAME).bash
	$(BIN) --completions zsh > $(ASSETS)/_$(NAME)
	$(BIN) --completions fish > $(ASSETS)/$(NAME).fish

deb: assets ## Build the .deb package
	$(CARGO) deb --no-build --locked $(TARGET_FLAG)

rpm: assets ## Build the .rpm package
	$(CARGO) generate-rpm $(TARGET_FLAG)

clean: ## Remove build output
	$(CARGO) clean
