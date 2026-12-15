ASSETS := target/assets

# Set TARGET (e.g. x86_64-unknown-linux-musl) to build and package a static
# binary for that target instead of the host one.
TARGET ?=
ifeq ($(TARGET),)
BIN := target/release/cewl-rs
TARGET_FLAG :=
else
BIN := target/$(TARGET)/release/cewl-rs
TARGET_FLAG := --target $(TARGET)
endif

build:
	cargo build --release --locked $(TARGET_FLAG)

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
	cargo deb --no-build --locked $(TARGET_FLAG)

rpm: assets
	cargo generate-rpm $(TARGET_FLAG)

clean:
	cargo clean

.PHONY: build test e2e compare coverage assets deb rpm clean
