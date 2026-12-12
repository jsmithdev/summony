#!/usr/bin/env python3
"""Mock MPRIS players for summony's D10 tests (run under dbus-run-session).

Implements just enough of the MPRIS2 D-Bus API for the media widget's
end-to-end test: two players on the session bus (one per connection,
like real players), each exposing the root and Player interfaces at
/org/mpris/MediaPlayer2. Play/Pause toggles PlaybackStatus;
Next/Previous walk a small track list.
"""

import os

import dbus
import dbus.bus
import dbus.mainloop.glib
import dbus.service

PROPS = "org.freedesktop.DBus.Properties"
ROOT_IFACE = "org.mpris.MediaPlayer2"
PLAYER_IFACE = "org.mpris.MediaPlayer2.Player"
PATH = "/org/mpris/MediaPlayer2"


class MprisPlayer(dbus.service.Object):
    def __init__(self, bus, identity, tracks, initial_status):
        super().__init__(bus, PATH)
        self.identity = identity
        self.tracks = tracks
        self.track_index = 0
        self.status = initial_status
        self.volume = 1.0
        self.position = 0

    def metadata(self):
        track = self.tracks[self.track_index]
        return dbus.Dictionary(
            {
                "xesam:title": track["title"],
                "xesam:artist": track["artist"],
                "mpris:artUrl": track.get("artUrl", ""),
                "mpris:length": track.get("length", 0),
            },
            signature="sv",
        )

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if interface == ROOT_IFACE:
            if name == "Identity":
                return self.identity
            if name == "DesktopEntry":
                return "mock.desktop"
            if name == "CanRaise":
                return False
            raise KeyError(name)
        if interface == PLAYER_IFACE:
            if name == "PlaybackStatus":
                return self.status
            if name == "Metadata":
                return self.metadata()
            if name == "Volume":
                return self.volume
            if name == "Position":
                return dbus.Int64(self.position)
            if name in ("CanPlay", "CanPause", "CanGoNext", "CanGoPrevious", "CanControl"):
                return True
            raise KeyError(name)
        raise dbus.exceptions.DBusException("unexpected interface")

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {}

    @dbus.service.method(PLAYER_IFACE)
    def Play(self):
        self.status = "Playing"

    @dbus.service.method(PLAYER_IFACE)
    def Pause(self):
        self.status = "Paused"

    @dbus.service.method(PLAYER_IFACE)
    def PlayPause(self):
        self.status = "Paused" if self.status == "Playing" else "Playing"

    @dbus.service.method(PLAYER_IFACE)
    def Stop(self):
        self.status = "Stopped"

    @dbus.service.method(PLAYER_IFACE)
    def Next(self):
        self.track_index = (self.track_index + 1) % len(self.tracks)

    @dbus.service.method(PLAYER_IFACE)
    def Previous(self):
        self.track_index = (self.track_index - 1) % len(self.tracks)


def main():
    import gi

    gi.require_version("GLib", "2.0")
    from gi.repository import GLib

    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)

    # Each real MPRIS player owns its bus name on its own connection, so
    # the two mock players use two session-bus connections (dbus.SessionBus
    # returns a per-process cached connection, which would not do).
    address = os.environ["DBUS_SESSION_BUS_ADDRESS"]
    bus1 = dbus.bus.BusConnection(address)
    # Exit when the private bus dies so the mock never outlives the run
    # (an orphaned mock keeps the recipe's stdout pipe open and hangs
    # piped consumers like `just test-media | tail`).
    bus1.set_exit_on_disconnect(True)
    bus1.request_name("org.mpris.MediaPlayer2.mockplayer1")
    MprisPlayer(
        bus1,
        "Mock Player One",
        [
            {
                "title": "Test Song",
                "artist": ["Mock Artist"],
                "artUrl": "file:///tmp/mock-art.png",
                "length": 123456,
            },
            {
                "title": "Test Song 2",
                "artist": ["Mock Artist"],
                "artUrl": "",
                "length": 234567,
            },
        ],
        "Playing",
    )

    bus2 = dbus.bus.BusConnection(address)
    bus2.set_exit_on_disconnect(True)
    bus2.request_name("org.mpris.MediaPlayer2.mockplayer2")
    MprisPlayer(
        bus2,
        "Mock Player Two",
        [
            {
                "title": "Other Song",
                "artist": ["Other Artist"],
                "artUrl": "",
                "length": 345678,
            }
        ],
        "Paused",
    )

    GLib.MainLoop().run()


if __name__ == "__main__":
    main()
