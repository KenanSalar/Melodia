---
paths:
  - crates/tunebirch-app/src/services/updater/**/*.rs
  - crates/tunebirch-platform/src/services/platform/install_kind/**/*.rs
  - crates/tunebirch/Cargo.toml
  - packaging/tunebirch-update-helper
  - packaging/io.github.kenansalar.Tunebirch.update.policy
  - packaging/build-rpm.sh
  - packaging/build-tarball.sh
  - packaging/uninstall-linux.sh
  - scripts/build-latest-json.py
---

# In-app updater

- **The polkit helper's path is spelled in four places**: `swap.rs`'s `HELPER` and its `rpm`/`deb`
  argv, `packaging/tunebirch-update-helper`'s `case`, the policy's `exec.path`, and both packages'
  install lines (`build-rpm.sh`, `crates/tunebirch/Cargo.toml`'s deb assets). Nothing pins them
  together.
- **The pre-rename `/usr/bin/melodia` link is spelled three times**: `build-rpm.sh`'s `%install`
  and `%files`, and the `link_name` entry in `crates/tunebirch/Cargo.toml`'s deb assets. Nothing
  pins them together; #116 removes all three.
- **A platform key is spelled in three tables**: `updater_contract.rs` holds `target::format_key`
  to `build-latest-json.py`'s `PLATFORM_PATTERNS`, but nothing holds
  `staging::install_method_for_key` to either.
- **A tarball install's files are named on both sides of the update**: `archive.rs` takes back out
  exactly the binary, `LICENSE` and `licenses/` that `build-tarball.sh` bundles under one top
  folder, and `uninstall-linux.sh` removes the `.new`, `.new.tar.gz` and `.old` files `staging.rs`
  and `swap.rs` leave beside the binary. Nothing pins either pair.
