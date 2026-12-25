# Contributing to Crosshair

## Build and test

Install [rustup](https://rustup.rs). It reads the Rust version from `rust-toolchain.toml`.

```sh
cargo run
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

A build from source never updates itself, because it has no update key.

## Add a setting

The tables `GLOBAL`, `PROFILE` and `APP` in `src/config.rs` describe every setting. The config file, the command line, and the
JSON schema follow from them. Afterwards, update the published schema:

```sh
cargo run -- schema > docs/config.schema.json
```

## Render the settings window to an image

```sh
cargo run --features snap -- --snap out/settings.png --scene pixelated
```

The scenes are listed under `scenes` in `src/app.rs`. The README images in `docs/screenshots` come from
`scripts/screenshots.sh`. Run it after you change the settings window.

## Change the icon

Draw in `assets/crosshair.svg`, then run `scripts/icons.sh`. It writes the icon files for every system.

## Publish a release

Before the first release, run `scripts/setup-release.sh` once. It needs the GitHub repository and a signed-in `gh`.
The script creates the key that signs updates and stores the private half as a GitHub Actions secret.

If that secret is lost, installed copies can't update anymore, because no other copy of the key exists.

For every release:

1. Set `version` in `Cargo.toml`.
2. Describe the changes for users in `docs/releases/<version>.md`. The release, the Settings page and `crosshair changelog`
   show this text, and the program doesn't build without it.
3. Run `cargo check` to update `Cargo.lock`.
4. Commit all three files, push them, and wait until the CI and Release runs on `main` pass.
   That Release run publishes nothing. It builds the dependencies, so that the next step is fast.
5. Push a tag with the same version, for example `git tag v0.2.0 && git push origin v0.2.0`.

`.github/workflows/release.yml` then builds every platform, signs `latest.json`, and publishes the release.
