# Releasing Canwu

Canwu publishes its Rust libraries to crates.io and uses GitHub tags and
releases as the immutable source reference for each version. Applications
should depend only on `canwu-api`; the foundation, model, mechanism, and runtime
crates are published to satisfy its dependency graph. Optional domain extensions
are published separately for applications that opt into them. `canwu-debug` is
a reference binary and is not published to crates.io.

## Release identity

All first-party crates use the root `[workspace.package].version` in lockstep.
A release is complete only when these identities agree:

- the version in `Cargo.toml`;
- the release commit;
- the annotated Git tag `v<version>`;
- every published `canwu-*` library crate;
- the GitHub Release attached to that tag.

Do not retag or republish a released version. If any published package is
wrong, fix it in a new SemVer release. Snapshot format and engine SemVer remain
separate contracts as described in [versioning.md](versioning.md).

## Prepare and verify

Work from a clean release commit and run, in a POSIX shell (Git Bash on
Windows):

```text
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo check --locked -p canwu-debug
RUSTDOCFLAGS=-Dwarnings cargo doc --locked --workspace --no-deps
cargo +1.88.0 check --locked --workspace --all-targets
```

The workspace declares Rust 1.88 as its minimum supported version. A release
must verify that claim explicitly rather than treating a successful build on
the development toolchain pinned in `rust-toolchain.toml` as MSRV proof.

CI runs only the first four commands. Once, on the release commit before it is
tagged, also run the pre-release tests that the `canwu-contributor-release`
skill lists in
[`.agents/skills/canwu-contributor-release/SKILL.md`](../.agents/skills/canwu-contributor-release/SKILL.md):
the public examples, the performance-harness checks, the release-only
`#[ignore]` scale tests in a release build, and the continuation gate. The
gate is the `continuation-gate` feature of `canwu-api`, a release test that CI
and applications never enable, so lint it with the feature on as well. The
commands also turn on `canwu-technology`'s feature of the same name, a hook
that only turns on `canwu-api`'s, so that crate's tests can expect the gate's
panic. Since 0.35.0 `canwu-sim` and `canwu-api` also have the measuring
feature `restore-stages`, which CI and applications never enable either, so
lint those two crates once with it on:

```text
cargo test --release --locked --workspace -- --ignored
cargo clippy --locked --workspace --all-targets --features canwu-api/continuation-gate,canwu-technology/continuation-gate -- -D warnings
cargo test --locked --workspace --features canwu-api/continuation-gate,canwu-technology/continuation-gate
cargo clippy --locked -p canwu-sim -p canwu-api --all-targets --features canwu-api/restore-stages -- -D warnings
```

Also compare the release's resource archive walk with the previous release's
on a quiet machine (`resource-owed-profile --part walk-direct`; the skill gives
the command). A warm walk more than 5 % slower than the previous release's, at
any filter size, blocks the release until the downstream has accepted the
figures.

Inspect every source package with `cargo package --locked --list -p <crate>`.
Each package must contain `LICENSE`, `NOTICE`, and `README.md`. Regenerate and
review the third-party notice bundle according to
[legal/third-party-licenses.md](legal/third-party-licenses.md). The notice
bundle is mandatory for compiled debug-client archives, not for library source
packages that contain no debug-client dependency graph.

Before the initial publication of a crate name, confirm that the name is still
available on crates.io. Never put a registry token in a repository file,
command transcript, release artifact, or CI log.

## Publish order

Publish from the tagged commit in dependency order. The human-readable crate
DAG is maintained in [`crates/README.md`](../crates/README.md). Wait until
crates.io can resolve every completed group before continuing:

1. `canwu-core`, `canwu-time`
2. `canwu-decision`, `canwu-event`, `canwu-knowledge`
3. `canwu-routing`, `canwu-sim`
4. `canwu-transport`
5. `canwu-api`
6. `canwu-information`, `canwu-society`, `canwu-technology`, `canwu-resource`,
   `canwu-law`, `canwu-military`, `canwu-movement`
7. `canwu-fiscal`, `canwu-culture`, `canwu-correspondence`,
   `canwu-history-research`, `canwu-production`, `canwu-military-reference-content`
8. `canwu-ming-fiscal`, `canwu-economy-reference-content`

No crate in a group may depend on another crate of the same group. Check it before
each release against `cargo metadata --no-deps` (`canwu-fiscal` depends on
`canwu-resource` since 0.19.0).

Every workspace crate that is not marked `publish = false` belongs to exactly
one group and is published with every release, including crates that no
downstream application currently uses. Lockstep versioning applies to the
registry as well as to the workspace; skipping a crate leaves its registry
version pinned to an older `canwu-api` that cannot coexist with the current one.

For each package, first run its dry-run and then publish the exact locked
source:

```text
cargo publish --locked --dry-run -p <crate>
cargo publish --locked -p <crate>
```

After the registry exposes the package, verify its version and dependency
metadata before publishing the next group. Finally, create a clean temporary
consumer crate that depends on `canwu-api = "=<version>"`, build it using the
registry only, and run a minimal public-API smoke test.

## GitHub release

Create the annotated tag from the verified release commit and push it without
force. A GitHub Release may be prepared as a draft before registry publication,
but publish the release only after every crates.io package and the external
consumer smoke test pass. Release notes must state the supported public API,
snapshot compatibility implications, major capabilities, known conformance
gaps, and verification performed.

Compiled `canwu-debug` archives are optional. If supplied, build each supported
target separately and include `LICENSE`, `NOTICE`, the third-party license
inventory, generated notices, and additional upstream notices.

## Authentication

The first publication of new crate names requires a short-lived crates.io API
token with the minimum necessary scope. After the crates exist, configure a
trusted publisher for every published crate and prefer GitHub Actions OIDC for
later releases. Remove or revoke bootstrap credentials after the first release.
