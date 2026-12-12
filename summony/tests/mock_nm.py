#!/usr/bin/env python3
"""Mock NetworkManager for summony's D8 tests (run under dbus-run-session).

Implements just enough of the NetworkManager D-Bus API for the Wi-Fi
widget's end-to-end test: three access points (one open, two locked),
a working radio toggle, and AddConnection/ActivateConnection that
switch the "current" connection.
"""

import dbus
import dbus.mainloop.glib
import dbus.service

NM = "org.freedesktop.NetworkManager"
PROPS = "org.freedesktop.DBus.Properties"


class AccessPoint(dbus.service.Object):
    def __init__(self, bus, path, ssid, strength, flags):
        super().__init__(bus, path)
        self.ssid = ssid
        self.strength = strength
        self.flags = flags

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if interface != NM + ".AccessPoint":
            raise dbus.exceptions.DBusException("unexpected interface")
        if name == "Ssid":
            return dbus.Array([dbus.Byte(b) for b in self.ssid], signature="y")
        if name == "Strength":
            return dbus.Byte(self.strength)
        if name == "Flags":
            return dbus.UInt32(self.flags)
        raise KeyError(name)

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {}


class DeviceWireless(dbus.service.Object):
    def __init__(self, bus, ap_paths):
        super().__init__(bus, "/org/freedesktop/NetworkManager/Devices/0")
        self.ap_paths = ap_paths

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if interface != NM + ".Device.Wireless":
            raise dbus.exceptions.DBusException("unexpected interface")
        if name == "AccessPoints":
            return dbus.Array(self.ap_paths, signature="o")
        raise KeyError(name)

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {}


class ConnectionProfile(dbus.service.Object):
    def __init__(self, bus, path, conn_id):
        super().__init__(bus, path)
        self.conn_id = conn_id

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if interface != NM + ".Connection":
            raise dbus.exceptions.DBusException("unexpected interface")
        if name == "Id":
            return self.conn_id
        raise KeyError(name)

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {}


class ActiveConnection(dbus.service.Object):
    def __init__(self, bus):
        super().__init__(bus, "/org/freedesktop/NetworkManager/ActiveConnection/0")
        self.conn = dbus.ObjectPath("/org/freedesktop/NetworkManager/Connections/0")

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if interface != NM + ".Connection.Active":
            raise dbus.exceptions.DBusException("unexpected interface")
        if name == "Connection":
            return self.conn
        raise KeyError(name)

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {}


class Settings(dbus.service.Object):
    def __init__(self, bus, nm):
        super().__init__(bus, "/org/freedesktop/NetworkManager/Settings")
        self.bus = bus
        self.nm = nm

    @dbus.service.method(NM + ".Settings", in_signature="a{sv}o", out_signature="o")
    def AddConnection(self, spec, device):
        conn_id = str(spec["connection"]["id"])
        path = f"/org/freedesktop/NetworkManager/Connections/{self.nm.next_conn}"
        self.nm.next_conn += 1
        ConnectionProfile(self.bus, path, conn_id)
        return dbus.ObjectPath(path)


class NetworkManager(dbus.service.Object):
    def __init__(self, bus, active):
        super().__init__(bus, "/org/freedesktop/NetworkManager")
        self.active = active
        self.wireless_enabled = True
        self.next_conn = 1

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if interface != NM:
            raise dbus.exceptions.DBusException("unexpected interface")
        if name == "WirelessEnabled":
            return self.wireless_enabled
        raise KeyError(name)

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {}

    @dbus.service.method(NM, in_signature="b")
    def SetWirelessEnabled(self, enabled):
        self.wireless_enabled = bool(enabled)

    @dbus.service.method(NM, out_signature="ao")
    def GetDevices(self):
        return dbus.Array(
            [dbus.ObjectPath("/org/freedesktop/NetworkManager/Devices/0")], signature="o"
        )

    @dbus.service.method(NM, out_signature="ao")
    def GetActiveConnections(self):
        return dbus.Array([dbus.ObjectPath(self.active.__dbus_object_path__)], signature="o")

    @dbus.service.method(NM, in_signature="ooo")
    def ActivateConnection(self, connection, device, specific_object):
        # The newly activated connection becomes the current one.
        self.active.conn = dbus.ObjectPath(str(connection))


def main():
    import gi

    gi.require_version("GLib", "2.0")
    from gi.repository import GLib

    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    # Exit when the private bus dies so the mock never outlives the run.
    bus.set_exit_on_disconnect(True)
    bus.request_name(NM)

    active = ActiveConnection(bus)
    nm = NetworkManager(bus, active)
    ConnectionProfile(bus, "/org/freedesktop/NetworkManager/Connections/0", "MockNet-5G")
    aps = [
        AccessPoint(bus, "/org/freedesktop/NetworkManager/AccessPoints/0", b"MockNet-5G", 92, 4),
        AccessPoint(bus, "/org/freedesktop/NetworkManager/AccessPoints/1", b"CafeOpen", 71, 0),
        AccessPoint(bus, "/org/freedesktop/NetworkManager/AccessPoints/2", b"OldWpa", 40, 2),
    ]
    DeviceWireless(bus, [a.__dbus_object_path__ for a in aps])
    Settings(bus, nm)

    GLib.MainLoop().run()


if __name__ == "__main__":
    main()
