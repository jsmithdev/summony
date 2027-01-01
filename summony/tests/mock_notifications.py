#!/usr/bin/env python3
"""Mock dunst/mako for summony's D11b/D14 tests (run under dbus-run-session).

Implements just enough of the daemon's D-Bus API for the notifications
widget's end-to-end tests. Default mode is dunst: the standard
org.freedesktop.Notifications interface (Notify/CloseNotification/
GetCapabilities/GetServerInformation) plus the private
org.dunstproject.cmd0 interface (Ping, NotificationListHistory,
NotificationCloseAll, NotificationClearHistory, NotificationRemoveFromHistory)
and the camelCase properties the widget reads (displayedLength/
historyLength/waitingLength). With SUMMONY_MOCK_MAKO=1 the mock instead
exports mako's fr.emersion.Mako interface and no cmd0 interface, so the
widget's dunst probe fails and detection falls through to mako.
"""

import os
import time

import dbus
import dbus.bus
import dbus.mainloop.glib
import dbus.service

PROPS = "org.freedesktop.DBus.Properties"
FDN = "org.freedesktop.Notifications"
CMD0 = "org.dunstproject.cmd0"
MAKO = "fr.emersion.Mako"
PATH = "/org/freedesktop/Notifications"
MAKO_PATH = "/fr/emersion/Mako"

APP = "Mock App"


def now_us():
    # Plain int: dbus.Int64(x) - int falls back to int.__sub__ and returns
    # a plain int, which overflows Int32 when serialized inside an sv dict.
    # _entry wraps the final value in dbus.Int64.
    return int(time.time() * 1_000_000)


class MockDunst(dbus.service.Object):
    def __init__(self, bus):
        super().__init__(bus, PATH)
        self._next_id = 0
        # Currently displayed notifications: (id, entry).
        self.displayed = []
        # History entries, newest first.
        self.history = []
        for summary, age_s in (
            ("History Two", 300),
            ("History One", 600),
            ("History Zero", 900),
        ):
            self.history.append(self._entry(summary, now_us() - age_s * 1_000_000))
        for summary, age_s in (("Display One", 120), ("Display Two", 60)):
            self._add_displayed(summary, now_us() - age_s * 1_000_000)

    def _entry(self, summary, t):
        self._next_id += 1
        return {
            "summary": summary,
            "appname": APP,
            "timestamp": dbus.Int64(t),
            "id": dbus.Int32(self._next_id),
            "urgency": "NORMAL",
        }

    def _add_displayed(self, summary, t):
        entry = self._entry(summary, t)
        self.displayed.append((entry["id"], entry))

    @dbus.service.method(FDN, in_signature="suossasa{sv}i", out_signature="u")
    def Notify(self, summary, replaces_id, app_name, app_icon, body, actions, hints, timeout):
        entry = self._entry(summary, now_us())
        self.displayed.append((entry["id"], entry))
        return dbus.UInt32(entry["id"])

    @dbus.service.method(FDN, in_signature="u")
    def CloseNotification(self, notification_id):
        for i, (nid, entry) in enumerate(self.displayed):
            if int(nid) == int(notification_id):
                self.displayed.pop(i)
                self.history.insert(0, entry)
                break

    @dbus.service.method(FDN, out_signature="as")
    def GetCapabilities(self):
        return []

    @dbus.service.method(FDN, out_signature="ssss")
    def GetServerInformation(self):
        return ("mockdunst", "summony", "1.13.2-mock", "1.2")

    @dbus.service.method(CMD0)
    def Ping(self):
        pass

    @dbus.service.method(CMD0, out_signature="aa{sv}")
    def NotificationListHistory(self):
        return [self._sv(e) for e in self.history]

    @dbus.service.method(CMD0)
    def NotificationCloseAll(self):
        for _ in range(len(self.displayed)):
            _, entry = self.displayed.pop(0)
            self.history.insert(0, entry)

    @dbus.service.method(CMD0)
    def NotificationClearHistory(self):
        self.history = []

    @dbus.service.method(CMD0, in_signature="i")
    def NotificationRemoveFromHistory(self, index):
        if 0 <= int(index) < len(self.history):
            self.history.pop(int(index))

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if interface != CMD0:
            raise KeyError(name)
        if name == "displayedLength":
            return dbus.UInt32(len(self.displayed))
        if name == "historyLength":
            return dbus.UInt32(len(self.history))
        if name == "waitingLength":
            return dbus.UInt32(0)
        if name == "paused":
            return False
        if name == "pauseLevel":
            return dbus.UInt32(0)
        raise KeyError(name)

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {}

    @staticmethod
    def _sv(entry):
        return dbus.Dictionary(
            {
                "summary": entry["summary"],
                "appname": entry["appname"],
                "timestamp": entry["timestamp"],
                "id": entry["id"],
                "urgency": entry["urgency"],
            },
            signature="sv",
        )


class MockMako(dbus.service.Object):
    """Mako mode (D14): no cmd0 interface, so the widget's dunst probe
    fails and detection falls through to fr.emersion.Mako. Mako entries
    carry no timestamps and use mako's hyphenated dict keys."""

    def __init__(self, bus):
        super().__init__(bus, MAKO_PATH)
        self._next_id = 0
        self.displayed = []
        self.history = []
        # (summary, body, urgency byte): 0 low, 1 normal, 2 critical.
        for summary, body, urgency in (
            ("Display One", "see https://example.com/d16", 1),
            ("Display Two", "", 0),
        ):
            self.displayed.append(self._entry(summary, body, urgency))
        # ListHistory is newest first (mako's own ordering).
        for summary, body, urgency in (
            ("History One", "first body", 1),
            ("History Two", "", 2),
            ("History Three", "third body", 0),
        ):
            self.history.append(self._entry(summary, body, urgency))

    def _entry(self, summary, body, urgency):
        self._next_id += 1
        return dbus.Dictionary(
            {
                "summary": summary,
                "body": body,
                "app-name": APP,
                "app-icon": "",
                "id": dbus.UInt32(self._next_id),
                "urgency": dbus.Byte(urgency),
            },
            signature="sv",
        )

    @dbus.service.method(MAKO, out_signature="aa{sv}")
    def ListNotifications(self):
        return self.displayed

    @dbus.service.method(MAKO, out_signature="aa{sv}")
    def ListHistory(self):
        return self.history

    @dbus.service.method(MAKO, in_signature="a{sv}")
    def DismissNotifications(self, args):
        # Deviation from real mako (D15 e2e): real mako dismisses live
        # (displayed) notifications by id/app/summary — history is not
        # dismissible there. This mock also honors dismissals of history
        # entries so the test can verify the per-entry remote-dismiss path
        # end to end: a displayed match moves to history like real mako;
        # a history match is removed.
        wanted_id = int(args.get("id", -1))
        wanted_app = str(args.get("app", ""))

        def match(entry):
            return int(entry["id"]) == wanted_id and (
                not wanted_app or str(entry["app-name"]) == wanted_app
            )

        for i, entry in enumerate(self.displayed):
            if match(entry):
                self.displayed.pop(i)
                self.history.insert(0, entry)
                return
        for i, entry in enumerate(self.history):
            if match(entry):
                self.history.pop(i)
                return


def main():
    import gi

    gi.require_version("GLib", "2.0")
    from gi.repository import GLib

    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)

    address = os.environ["DBUS_SESSION_BUS_ADDRESS"]
    bus = dbus.bus.BusConnection(address)
    # Exit when the private bus dies so the mock never outlives the run
    # (an orphaned mock keeps the recipe's stdout pipe open and hangs
    # piped consumers like `just test-notifications | tail`).
    bus.set_exit_on_disconnect(True)
    # This system's session bus config auto-launches the real dunst when
    # org.freedesktop.Notifications is called, so the recipe must not
    # probe the name — wait for this marker instead. Fail loudly if we
    # lose the name race (the test would otherwise talk to real dunst).
    # DBUS_REQUEST_NAME_REPLY_PRIMARY_OWNER (1) per the D-Bus spec; this
    # dbus-python build exposes no named constant for it.
    result = bus.request_name(FDN)
    if int(result) != 1:
        raise SystemExit(f"mock dunst: did not acquire {FDN} (result {result})")
    mako_mode = os.environ.get("SUMMONY_MOCK_MAKO") == "1"
    if mako_mode:
        MockMako(bus)
    else:
        MockDunst(bus)
    ready = os.environ.get("SUMMONY_MOCK_READY_FILE")
    if ready:
        with open(ready, "w") as f:
            f.write("ready\n")
    print("mock mako ready" if mako_mode else "mock dunst ready", flush=True)

    GLib.MainLoop().run()


if __name__ == "__main__":
    main()
