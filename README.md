# rust-vendor — Linux-only pruning notes

This directory is the vendored crate source shared by all Rust builds in
this repo (cargo `--offline`, directory source). It is produced by
`cargo vendor` across the seven uutils projects and then slimmed down by
`../../scripts/prune-rust-vendor.sh` (run it again after any dependency
update).

## Why pruning was needed

`cargo vendor` exports **every** crate in each project's `Cargo.lock`,
including dependencies gated on non-Linux targets. Roughly 430 MB of the
937 MB tree was dead weight for us: the `windows-*` API bindings
(222 MB), `winapi` import libraries (105 MB), `aws-lc-sys` (67 MB),
`openssl-src` (37 MB), `web-sys`, ICU data, macOS (`objc2`, `kqueue`),
Redox, Hermit and wasm crates. None of that is ever compiled for Linux.

## How the keep set is computed

`scripts/prune-rust-vendor.sh` runs
`cargo metadata --format-version 1 --offline --filter-platform <triple>`
with the **exact feature flags the pipeline builds with**
(`docker/stage-userland.sh`: default features for most projects,
`--no-default-features --features …` for procps, `--features pam` for
shadow), following only normal/build dependency edges — dev-only crates
(test and bench harnesses such as `codspeed` and `statrs`) are resolved
but never compiled by `cargo build`, so they become stubs too. The
target list is a union of 24 Linux triples — every arch cfg axis
(x86, x86_64, arm, aarch64, riscv32/64, loongarch64, powerpc,
powerpc64(le), s390x, mips, mips64, sparc, sparc64, csky, hexagon, m68k)
on both musl and gnu env axes — over all seven uutils projects. The
union of the resolve graphs is what any Linux build (any processor)
**actually compiles**. Everything else becomes a stub — including
crates that are resolvable-but-never-compiled for us: optional deps
(`zip` via the disabled `uudoc` feature), alternative crypto backends
(`aws-lc-sys`, `openssl-src`; our builds use the system OpenSSL through
linux-pam, not either Rust backend), and deps gated on other platforms
(`utmp-classic`, all the `windows-*`/`web-sys` trees). The list
intentionally covers arches we do not build yet (aarch64 is the only
current target), so future ports need no re-vendoring.

**Caveat:** if the feature flags in `docker/stage-userland.sh` change,
re-run the script — a crate the new flags compile must not be a stub.
Enabling optional features like `uudoc` without re-running the script
will fail on stubbed crates such as `zip`.

## Problems hit during the first attempts, and the fixes

The first version of the script simply deleted the unused crate
directories. That broke the offline build in three successive ways; each
failure taught one constraint, and the current stub design satisfies all
of them:

1. **`no matching package named 'zip' found … required by package
   coreutils`** (`cargo build --release --locked --offline`)
   `zip` is an *optional* dependency of coreutils (behind the `uudoc`
   feature, disabled in our builds). Lesson: cargo's `--locked`
   resolution requires a manifest summary for **every** package in
   `Cargo.lock`, whether or not its feature is enabled. Fix: compute the
   keep set with `--all-features`, so optional deps stay available.

2. **`no matching package named 'utmp-classic' found … required by
   package uucore`**
   `utmp-classic` is declared in uucore under
   `[target.'cfg(target_os = "openbsd")'.dependencies]` — a target we
   never build. Lesson: `--locked` resolution needs summaries even for
   deps gated on *other platforms*; filtering by `--filter-platform` is
   about what gets **compiled**, not what must be **resolvable**. Fix:
   never remove a vendored crate outright — replace it with a resolution
   stub (real `Cargo.toml` + `.cargo-checksum.json` trimmed to it).

3. **`failed to parse manifest … winapi-x86_64-pc-windows-gnu-0.4.0:
   no targets specified in the manifest`**
   Some crates have no explicit `[lib]`/`[[bin]]` section, so a stub
   without any source file fails to parse. Fix: stubs also create empty
   placeholder targets (`src/lib.rs`, `src/main.rs`), empty files for
   every explicit `path = "…"`/`build = "…"` reference, and record all of
   them in the checksum file.

## What a stub is

For each pruned crate the directory keeps:

- the real `Cargo.toml` (needed for the resolution summary),
- `.cargo-checksum.json` reduced to the stub files (keeps the original
  `"package"` checksum so the lock entry still validates),
- empty placeholder targets so the manifest parses.

A stub is only ever read at **resolution** time. Since the crate is not
in any Linux compile unit, cargo never verifies or builds its files, so
a stub is a few KB instead of megabytes. Do not hand-edit stubs; re-run
`scripts/prune-rust-vendor.sh` (idempotent) instead.

## Stripped upstream packaging accidents

Two kinds of content are stripped because `cargo build` never uses them:

- **Dev-only crates** (`codspeed`, `statrs`, `assert_cmd`, …) are only
  resolved, never compiled — they become stubs like any other
  non-compiled crate.
- **Non-compile content of kept crates**: crates.io packages are full
  source repositories, so each kept crate carries its own `tests/` (or
  nix's `test/`), `examples/`, `benches/`, `docs/`, `testdata/`,
  `.github/`, `Cargo.lock` and insta `.snap` fixtures (~80 MB in
  total). `cargo build` compiles none of that, so the script removes
  them and rewrites the crate's `.cargo-checksum.json` to match the
  remaining files. `src/`, build scripts, `Cargo.toml`, license files
  and data dirs are untouched — the icu `.data` files (51 MB) and bstr's
  `.dfa` tables for example are `include!`d into the final binaries and
  are genuinely required.

`vcpkg-0.2.15/test-data` was the worst case: 810 fixture files with 122
prebuilt Windows DLLs and 10 iOS/macOS static libraries, published to
crates.io because the manifest has no `include`/`exclude` filter. Since
vcpkg is only in the resolve graph and never compiled for Linux builds,
its directory is now a stub, which removes the fixtures entirely. The
same applies to `aws-lc-sys`: its 893 `.S` assembly files are upstream
sources of an alternative crypto backend we never compile (our OpenSSL
comes from linux-pam's system build), so the crate is a stub as well.

## Verification

After pruning, both consumers of this tree were verified offline
(`--network none`):

- `docker/run.sh userland` — all seven uutils projects compile.
- `docker/run.sh audit` — `cargo deny check licenses` passes on all
  seven projects (deny reads the stub manifests fine; the pruned crates
  are permissively licensed anyway, and none ship in the image).
