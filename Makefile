BIN := target/release/cewl-rs
ASSETS := target/assets

build:
	cargo build --release --locked

test:
	cargo fmt --all -- --check
	cargo clippy --all-targets --locked -- -D warnings
	cargo test --locked

e2e:
	cargo test --locked --test e2e

compare: build
	scripts/compare.sh $(BIN)
	cargo test --locked --test e2e -- --ignored

coverage:
	cargo llvm-cov --locked

assets: build
	mkdir -p $(ASSETS)
	$(BIN) --man > $(ASSETS)/cewl-rs.1
	$(BIN) --completions bash > $(ASSETS)/cewl-rs.bash
	$(BIN) --completions zsh > $(ASSETS)/_cewl-rs
	$(BIN) --completions fish > $(ASSETS)/cewl-rs.fish

deb: assets
	cargo deb --no-build --locked

rpm: assets
	cargo generate-rpm

clean:
	cargo clean

.PHONY: build test e2e compare coverage assets deb rpm clean
