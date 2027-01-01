# Release

Plan for the first public release (v0.2.1) and AUR packaging.

## Current state

- `packaging/arch/PKGBUILD` — builds from git tag `v$pkgver`; installs the `summony` binary and the `summony.svg` icon (no `.desktop` file — not meant for app lists). `arch=('x86_64' 'aarch64')`, `license=('GPL-3.0-only')`, `optdepends` for the optional widget backends.
- `.SRCINFO` generated next to the PKGBUILD (`makepkg --printsrcinfo`).
- License: `LICENSE` (verbatim GPL-3.0 text), `license = "GPL-3.0-or-later"` in the Cargo workspace + member manifests, `license=('GPL-3.0-or-later')` in the PKGBUILD.
- `.github/workflows/release-arch.yml` builds `summony-*.pkg.tar.zst` in an Arch container on `v*` tag push and attaches it to the GitHub release.
- AUR name `summony` is **available** (no package exists — verified 404 on aur.archlinux.org).
- **No git tags pushed yet**; local `main` is 1 commit ahead of `origin/main`.

## Release automation

- `just release <version> [<ssh-key-path>]` — full release in one go: bumps the version (Cargo.toml + PKGBUILD `pkgver`, `pkgrel=1`), refreshes `Cargo.lock` + `.SRCINFO`, commits, tags `v<version>`, pushes branch + tag, then publishes to the AUR (skipped if no key is given).
- `just aur-push [<ssh-key-path>] [remote]` — publishes `packaging/arch/{PKGBUILD,.SRCINFO}` to the AUR repo (default `ssh://aur@aur.archlinux.org/summony.git`); no-op if the AUR repo already matches.
- Prereqs for the AUR steps: the ssh key must be registered on your AUR account, and the package must exist on AUR (created at https://aur.archlinux.org/ once) — the recipe errors with a reminder otherwise.

## TODO

### Before tagging

- [x] Pick a license; add `LICENSE`, a `license` field in `Cargo.toml`, and `license=(...)` in the PKGBUILD. — applied as SPDX `GPL-3.0-or-later` (plain GPL-3.0 text in `LICENSE`).
- [x] Add `optdepends` to the PKGBUILD for the optional widget backends: `bluez` · `networkmanager`/`iwd` · `dunst`/`mako` · `pipewire`/`pipewire-pulse`/`wireplumber` · `cliphist`.
- [x] Add `aarch64` to `arch`.
- [x] Ship `summony.svg` to `/usr/share/icons/hicolor/scalable/apps/` (no `.desktop` file).
- [x] Generate `.SRCINFO` (`makepkg --printsrcinfo > .SRCINFO`); it gets committed together with the push below.
- [ ] Push the pending local commit on `main` (tag should include it).
- [ ] Push tag `v0.2.1` — both the PKGBUILD source and the release workflow depend on it.
- [ ] Watch the first `release-arch.yml` run; confirm the `.pkg.tar.zst` is attached to the GitHub release.
- [ ] Keep versions in sync manually: the workflow seds `pkgver` from the tag but never commits it back — bump `pkgver` in `packaging/arch/PKGBUILD` (and the Cargo workspace version) as part of each release; bump `pkgrel` for packaging-only changes.

### AUR submission (held until the cleanup above is pushed — see Q6)

- [ ] Register an AUR account and upload an SSH key.
- [ ] Publish `PKGBUILD` + `.SRCINFO` to the AUR repo — `just aur-push <ssh-key-path>` (clone/copy/commit/push) does it.
- [ ] Test-install on a clean Arch system: `yay -S summony` / `paru -S summony`; verify `summony --gapplication-service` + `summony status` work.
- [x] Update README install section: replace "An AUR package is planned" with `paru -S summony` / `yay -S summony` instructions. — done locally; lands with the push.

### Ongoing (each release)

- [ ] Run `just release <version> <ssh-key-path>` — bump + lock + `.SRCINFO` + commit + tag + push + AUR publish in one go.
- [ ] Packaging-only resync without a version bump: `just aur-push <ssh-key-path>`.
- [x] Consider a `just` recipe or script to automate the version bump and AUR sync. — added `just release` + `just aur-push`; dry-run tested against a local bare origin and a fake key (everything up to real AUR auth).

## Questions

1. **License?** Nothing in the repo declares one. Which license (MIT / Apache-2.0 / GPL-3.0 / …)? This blocks `license=(...)` in the PKGBUILD, which AUR expects.
   A: GPL-3.0 — *applied as `GPL-3.0-or-later`.*
2. **Architectures:** PKGBUILD is `x86_64` only. Add `aarch64`? (`gtk4-layer-shell` is in Arch extra for aarch64 too.)
   A: doesnt seem like it'd hurt so sure — *applied.*
3. **Run tests during packaging?** Should the PKGBUILD get a `check()` running `cargo test`, or keep builds lean and rely on CI? Note: widget tests need a private D-Bus session (`just test-wifi`, `test-bluetooth`, …), so plain `cargo test` won't cover them.
   A: lets keep builds lean — *no `check()` added.*
4. **AUR maintenance:** who pushes to the AUR repo, and do we want the workflow to auto-sync the AUR repo on tag push (needs an AUR deploy key in repo secrets) or keep it manual?
   A: lets do manual for now.
5. **Desktop integration:** ship `summony.svg` to `/usr/share/icons/hicolor/scalable/apps/` and a `.desktop` file, or keep the package binary-only since `summony install-service` handles autostart?
   A: i don't think there is a benefit to showing summony in any app list so we shouldn't have a .desktop file. we could ship the icon though. — *icon shipped, no `.desktop`.*
6. **First AUR version:** submit `0.2.1` as-is, or hold the AUR submission until after the license/PKGBUILD cleanup above lands?
   A: lets hold the submission until we are done — *cleanup done; submission waits on the push/tag.*