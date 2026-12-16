# ARM Rust preview

This is an isolated Rust migration workspace. It is not yet a replacement for the
Python ARM service and must not be used as a production ripping container.

## Current commands

Run from the repository root:

```sh
cargo run --manifest-path rust/arm-rs/Cargo.toml -- scan
cargo run --manifest-path rust/arm-rs/Cargo.toml -- inspect --device /dev/sr0
cargo run --manifest-path rust/arm-rs/Cargo.toml -- rip --device /dev/sr0
cargo run --manifest-path rust/arm-rs/Cargo.toml -- serve
```

The `rip` command is dry-run by default. A raw extraction only runs when both
`--execute` is supplied and `ARM_RS_ENABLE_RIPPING=true` is set in the process
environment. This currently invokes MakeMKV for DVD/Blu-ray, abcde for audio CD,
or dd for data discs. Output is retained under `RAW_PATH/arm-rs-job-<id>`;
transcoding, media organization and raw-file cleanup are deliberately not run.

A typed MakeMKV robot-output parser is available in `src/makemkv.rs` for drive, disc,
title, stream, progress and message records. The current rip worker does not yet use
these records to drive title selection or UI progress.

The HTTP preview is read-only and exposes:

- `GET /` — simple dashboard
- `GET /health` — health/version response
- `GET /api/v1/drives` — optical drive and tray state
- `GET /api/v1/jobs` — Rust-worker jobs

Rust jobs use `arm_rs_*` tables in the existing SQLite file. Existing Python/SQLAlchemy
tables are neither altered nor read as Rust-owned records.

## Development

```sh
cargo fmt --manifest-path rust/arm-rs/Cargo.toml
cargo test --manifest-path rust/arm-rs/Cargo.toml
cargo clippy --manifest-path rust/arm-rs/Cargo.toml --all-targets
```

Linux optical-drive integration requires a passed-through `/dev/srN` device and
working `udevadm`/MakeMKV/abcde/dd binaries as applicable. Unit tests do not
require optical hardware.
