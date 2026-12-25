# Contributing

Bug reports and pull requests are welcome. Keep PRs small and focused on one change. Please follow the [code of conduct](CODE_OF_CONDUCT.md).

## Build and test

```bash
make build      # cargo build --release
make test       # all tests
make check      # fmt check, clippy and all tests, like CI
make e2e        # runs the binary against the fixture site
make compare    # side by side with cewl, needs cewl installed
```

Tests only run against the local fixture site in `tests/fixtures/site`, served on 127.0.0.1. Don't add tests that hit real websites.

## Code style

* Run `cargo fmt` before committing
* `cargo clippy --all-targets -- -D warnings` must pass
* Add a test for new behavior

## CeWL

cewl-rs is a clean-room rewrite under the MIT license. Don't copy or translate code from CeWL. Compare behavior only, by running both tools against the fixture site (`make compare`).

## Releases

1. Bump `version` in `Cargo.toml` and add a section to `CHANGELOG.md`
2. Tag the commit: `git tag -a v0.2.0 -m "Release v0.2.0"`
3. Push the tag: `git push origin v0.2.0`
4. Start the release: `gh workflow run release.yml --ref v0.2.0`

The release workflow checks that the tag matches `Cargo.toml`, runs the tests, builds the .deb and .rpm packages and attaches them to a GitHub Release. It also measures test coverage with cargo-llvm-cov and publishes the docs site with `coverage.json` for the badge (only once the repository is public).
