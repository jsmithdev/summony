#!/usr/bin/env python3
"""Mock BlueZ for summony's D9 tests (run under dbus-run-session).

Implements just enough of the BlueZ D-Bus API for the Bluetooth
widget's end-to-end test: an ObjectManager at / exposing one adapter
and three devices, a working power toggle (devices are unregistered
when powered off, like real BlueZ), a scan toggle, and per-device
Connect/Disconnect.
"""

import dbus
import dbus.mainloop.glib
import dbus.service

BLUEZ = "org.bluez"
ADAPTER_IFACE = "org.bluez.Adapter1"
DEVICE_IFACE = "org.bluez.Device1"
PROPS = "org.freedesktop.DBus.Properties"
OM = "org.freedesktop.DBus.ObjectManager"


class BtDevice(dbus.service.Object):
    def __init__(self, bus, path, name, alias, paired, connected):
        super().__init__(bus, path)
        self.name = name
        self.alias = alias
        self.paired = paired
        self.connected = connected

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if interface != DEVICE_IFACE:
            raise dbus.exceptions.DBusException("unexpected interface")
        if name == "Name":
            return self.name
        if name == "Alias":
            return self.alias
        if name == "Paired":
            return self.paired
        if name == "Connected":
            return self.connected
        raise KeyError(name)

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {}

    @dbus.service.method(DEVICE_IFACE)
    def Connect(self):
        self.connected = True

    @dbus.service.method(DEVICE_IFACE)
    def Disconnect(self):
        self.connected = False


class BtAdapter(dbus.service.Object):
    def __init__(self, bus):
        super().__init__(bus, "/org/bluez/hci0")
        self.powered = True
        self.discovering = False

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if interface != ADAPTER_IFACE:
            raise dbus.exceptions.DBusException("unexpected interface")
        if name == "Powered":
            return self.powered
        if name == "Discovering":
            return self.discovering
        if name == "Alias":
            return "MockAdapter"
        if name == "Name":
            return "MockAdapter"
        raise KeyError(name)

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {}

    @dbus.service.method(PROPS, in_signature="ssv")
    def Set(self, interface, name, value):
        if interface != ADAPTER_IFACE:
            raise dbus.exceptions.DBusException("unexpected interface")
        if name == "Powered":
            self.powered = bool(value)
            return
        raise KeyError(name)

    @dbus.service.method(ADAPTER_IFACE)
    def StartDiscovery(self):
        self.discovering = True

    @dbus.service.method(ADAPTER_IFACE)
    def StopDiscovery(self):
        self.discovering = False


class ObjectManager(dbus.service.Object):
    def __init__(self, bus, adapter, devices):
        super().__init__(bus, "/")
        self.adapter = adapter
        self.devices = devices

    @dbus.service.method(OM, out_signature="a{oa{sa{sv}}}")
    def GetManagedObjects(self):
        objects = {
            self.adapter.__dbus_object_path__: {
                ADAPTER_IFACE: {
                    "Powered": self.adapter.powered,
                    "Discovering": self.adapter.discovering,
                    "Alias": "MockAdapter",
                    "Name": "MockAdapter",
                }
            }
        }
        # Real BlueZ unregisters devices when the adapter is powered off.
        if self.adapter.powered:
            for d in self.devices:
                objects[d.__dbus_object_path__] = {
                    DEVICE_IFACE: {
                        "Name": d.name,
                        "Alias": d.alias,
                        "Paired": d.paired,
                        "Connected": d.connected,
                    }
                }
        return objects


def main():
    import gi

    gi.require_version("GLib", "2.0")
    from gi.repository import GLib

    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    # Exit when the private bus dies so the mock never outlives the run.
    bus.set_exit_on_disconnect(True)
    bus.request_name(BLUEZ)

    adapter = BtAdapter(bus)
    devices = [
        BtDevice(bus, "/org/bluez/hci0/dev_AA", "Headset", "Headset", True, True),
        BtDevice(bus, "/org/bluez/hci0/dev_BB", "Keyboard", "Keyboard", True, False),
        BtDevice(bus, "/org/bluez/hci0/dev_CC", "Mouse", "Mouse", False, False),
    ]
    ObjectManager(bus, adapter, devices)

    GLib.MainLoop().run()


if __name__ == "__main__":
    main()
