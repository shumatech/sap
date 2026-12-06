<!-- Copyright (c) 2026 Scott Shumate -->
<!-- SPDX-License-Identifier: MIT -->

# Releasing sap

The steps for a release `X.Y.Z` (DESIGN.md §6.4, §6.5). Publishing to the AUR needs
`pacman-contrib` (`updpkgsums`) and `namcap`.

## 1. Prepare

1. **Migrations:** squash the migrations added since the last release into one (DESIGN.md §4.7).
   Released migrations are never edited.
2. **Version:** in the workspace `Cargo.toml`, set `X.Y.Z` as `[workspace.package] version` and
   as the internal crates' versions in `[workspace.dependencies]`, then run `cargo check` to
   update `Cargo.lock`. In both PKGBUILDs (`packaging/aur/*/PKGBUILD`), set `pkgver=X.Y.Z` and
   `pkgrel=1`.
3. **Checks:** `cargo xtask ci`, `cargo xtask dist` (the tarball builds, `sha256sum -c` passes),
   and the manual test matrix (DESIGN.md §7.8).
4. **Commit** `Release X.Y.Z`.

## 2. Tag

```sh
git tag -a vX.Y.Z -m "sap X.Y.Z"
git push origin main vX.Y.Z
```

The tag runs `.github/workflows/release.yml`. It checks that the tag is `v` plus the workspace's
version, builds the tarballs on x86_64 and aarch64, and creates the GitHub Release with both
tarballs and their `.sha256` files and generated notes. Check the release page once the
workflow is done, and edit the notes if needed.

## 3. AUR

Each package is its own AUR repository: `ssh://aur@aur.archlinux.org/sap.git` and
`ssh://aur@aur.archlinux.org/sap-bin.git`. For each:

1. Copy `packaging/aur/<package>/PKGBUILD` into the AUR checkout.
2. `updpkgsums` fills in the checksums from the release (the source archive for `sap`, the
   tarballs for `sap-bin`).
3. `makepkg -f` builds it, then `namcap PKGBUILD` and `namcap <package>-X.Y.Z-1-*.pkg.tar.zst`
   check it. `makepkg -si` installs it to try it.
4. `makepkg --printsrcinfo > .SRCINFO`.
5. Commit `PKGBUILD` and `.SRCINFO` (`Update to X.Y.Z`) and push.

Then copy the checksums `updpkgsums` wrote back into `packaging/aur/`, so the repository's
PKGBUILDs match what was published, and commit them.
