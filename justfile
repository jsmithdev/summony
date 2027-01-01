# aboot:begin file="justfile" version="2"
# summony — just recipes (https://github.com/casey/just)

default:
	@just --list

build:
	cargo build --workspace

test:
	cargo test --workspace

# D8: Wi-Fi widget tests against a mock NetworkManager on a private bus.
test-wifi:
	#!/usr/bin/env bash
	set -euo pipefail
	dbus-run-session -- bash -c '
		python3 summony/tests/mock_nm.py &
		MOCK_PID=$!
		trap "kill $MOCK_PID 2>/dev/null" EXIT
		for i in $(seq 1 50); do
			dbus-send --session --print-reply --dest=org.freedesktop.NetworkManager /org/freedesktop/NetworkManager org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1 && break
			sleep 0.1
		done
		SUMMONY_MOCK_DBUS=1 cargo test -p summony wifi
	'

# D9: Bluetooth widget tests against a mock BlueZ on a private bus.
test-bluetooth:
	#!/usr/bin/env bash
	set -euo pipefail
	dbus-run-session -- bash -c '
		python3 summony/tests/mock_bluetooth.py &
		MOCK_PID=$!
		trap "kill $MOCK_PID 2>/dev/null" EXIT
		for i in $(seq 1 50); do
			dbus-send --session --print-reply --dest=org.bluez / org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1 && break
			sleep 0.1
		done
		SUMMONY_MOCK_DBUS=1 cargo test -p summony bluetooth
	'

# D10: Media widget tests against mock MPRIS players on a private bus.
test-media:
	#!/usr/bin/env bash
	set -euo pipefail
	dbus-run-session -- bash -c '
		python3 summony/tests/mock_mpris.py &
		MOCK_PID=$!
		trap "kill $MOCK_PID 2>/dev/null" EXIT
		for i in $(seq 1 50); do
			dbus-send --session --print-reply --dest=org.mpris.MediaPlayer2.mockplayer1 /org/mpris/MediaPlayer2 org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1 && break
			sleep 0.1
		done
		SUMMONY_MOCK_DBUS=1 cargo test -p summony media
	'

# D11b/D14: Notifications widget tests against mock notification daemons on
# a private bus, in two phases: dunst (FDN + cmd0), then mako (only
# fr.emersion.Mako, no cmd0 — the dunst probe must fail so detection falls
# through to mako).
# NOTE: do not probe org.freedesktop.Notifications to wait for readiness —
# this system's session bus config auto-launches the real dunst on first
# call, which would win the name over the mock. The mock touches a marker
# file once it owns the name.
test-notifications:
	#!/usr/bin/env bash
	set -euo pipefail
	dbus-run-session -- bash -c '
		# -u: print a name without creating the file — the mock creates it.
		READY=$(mktemp -u)
		export SUMMONY_MOCK_READY_FILE=$READY
		python3 summony/tests/mock_notifications.py &
		MOCK_PID=$!
		trap "kill $MOCK_PID 2>/dev/null; rm -f $READY" EXIT
		for i in $(seq 1 50); do
			[ -f "$READY" ] && break
			sleep 0.1
		done
		[ -f "$READY" ] || { echo "mock dunst did not become ready" >&2; exit 1; }
		SUMMONY_MOCK_DBUS=1 cargo test -p summony notifications
		# D14 mako phase: restart the mock without the dunst cmd0 interface;
		# the dunst probe must fail so detection falls through to mako.
		# (no apostrophes in here — this text lives inside a single-quoted
		# bash -c argument in the outer shell)
		kill $MOCK_PID 2>/dev/null || true
		rm -f "$READY"
		READY=$(mktemp -u)
		export SUMMONY_MOCK_READY_FILE=$READY
		export SUMMONY_MOCK_MAKO=1
		python3 summony/tests/mock_notifications.py &
		MOCK_PID=$!
		# Re-arm the trap: it expands $MOCK_PID/$READY at set time, so it
		# must point at the mako mock for cleanup.
		trap "kill $MOCK_PID 2>/dev/null; rm -f $READY" EXIT
		for i in $(seq 1 50); do
			[ -f "$READY" ] && break
			sleep 0.1
		done
		[ -f "$READY" ] || { echo "mock mako did not become ready" >&2; exit 1; }
		SUMMONY_MOCK_DBUS=1 cargo test -p summony mock_mako
	'

lint:
	cargo clippy --workspace --all-targets -- -D warnings
	cargo fmt --all --check

daemon:
	cargo run -p summony -- --gapplication-service

client:
	cargo run -p summony --

clear:
	pkill -TERM -x summony || true
	pkill -TERM -f 'cargo run -p summony -- --gapplication-[s]ervice' || true
	sleep 1
	kill -9 $(pidof summony) || true

# Check build dependencies; sudo pacman only runs when something is missing.
deps:
	#!/usr/bin/env bash
	set -euo pipefail
	# `pacman -Q` (v6+) resolves groups, so base-devel is checked like the rest.
	missing=()
	for pkg in base-devel pkgconf gtk4 libadwaita gtk4-layer-shell; do
		pacman -Q "$pkg" >/dev/null 2>&1 || missing+=("$pkg")
	done
	if [ "${#missing[@]}" -gt 0 ]; then
		sudo pacman -S --needed "${missing[@]}"
	fi

install: deps
	cargo build --release --locked --package summony
	install -Dm755 target/release/summony "$HOME/.local/bin/summony"
	summony --gapplication-service
# aboot:end
