"""Small ScreenCast service for the private D-Bus session in test-wayland.sh."""

from pathlib import Path
import socket

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

DESKTOP = "/org/freedesktop/portal/desktop"
SCREENCAST = "org.freedesktop.portal.ScreenCast"
SESSION = "org.freedesktop.portal.Session"
PROPERTIES = "org.freedesktop.DBus.Properties"
DISPLAY, WINDOW = 1, 2


class Request(dbus.service.Object):
    @dbus.service.signal("org.freedesktop.portal.Request", signature="ua{sv}")
    def Response(self, status, reply):
        pass


class Session(dbus.service.Object):
    released = False

    @dbus.service.method(SESSION)
    def Close(self):
        self.released = True

    @dbus.service.signal(SESSION, signature="a{sv}")
    def Closed(self, properties):
        pass


def object_path(kind, sender, token):
    client = sender[1:].replace(".", "_")
    return f"{DESKTOP}/{kind}/{client}/{token}"


class ScreenCast(dbus.service.Object):
    def __init__(self, runtime: Path, node, serial):
        dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
        self.bus = dbus.SessionBus()
        self.owner = dbus.service.BusName("org.freedesktop.portal.Desktop", self.bus)
        super().__init__(self.bus, DESKTOP)
        self.remote = runtime / "pipewire-0"
        self.node = node
        self.serial = serial
        self.opened = 0
        self.kind = WINDOW
        self.cancel = False
        self.revoke = False
        self.defer_start = False
        self.pending = None

    def reply(self, sender, options, data, status=0, defer=False):
        path = object_path("request", sender, options["handle_token"])
        request = Request(self.bus, path)
        if defer:
            self.pending = lambda: request.Response(status, data)
        elif status is not None:
            GLib.idle_add(request.Response, status, data)
        return dbus.ObjectPath(path)

    @dbus.service.method(PROPERTIES, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {"version": dbus.UInt32(6), "AvailableSourceTypes": dbus.UInt32(DISPLAY | WINDOW),
                "AvailableCursorModes": dbus.UInt32(3)}

    @dbus.service.method(PROPERTIES, in_signature="ss", out_signature="v")
    def Get(self, interface, prop):
        return self.GetAll(interface)[prop]

    @dbus.service.method(SCREENCAST, in_signature="a{sv}", out_signature="o", sender_keyword="sender")
    def CreateSession(self, options, sender):
        self.path = object_path("session", sender, options["session_handle_token"])
        self.session = Session(self.bus, self.path)
        return self.reply(sender, options, {"session_handle": self.path})

    @dbus.service.method(SCREENCAST, in_signature="oa{sv}", out_signature="o", sender_keyword="sender")
    def SelectSources(self, path, options, sender):
        assert path == self.path
        self.selection = options
        return self.reply(sender, options, {})

    @dbus.service.method(SCREENCAST, in_signature="osa{sv}", out_signature="o", sender_keyword="sender")
    def Start(self, path, parent, options, sender):
        assert path == self.path
        if self.cancel:
            return self.reply(sender, options, {}, status=1)
        if self.revoke:
            self.session.Closed({})
            # A revoked session may never complete the pending Start call.
            return self.reply(sender, options, {}, status=None)
        properties = dbus.Dictionary(signature="sv")
        if self.kind is not None:
            properties["source_type"] = dbus.UInt32(self.kind)
        if self.serial is not None:
            properties["pipewire-serial"] = dbus.UInt64(self.serial)
        streams = dbus.Array([(dbus.UInt32(self.node), properties)], signature="(ua{sv})")
        self.token = f"grant-{self.opened}"
        return self.reply(sender, options, {"streams": streams, "restore_token": self.token},
                          defer=self.defer_start)

    @dbus.service.method(SCREENCAST, in_signature="oa{sv}", out_signature="h")
    def OpenPipeWireRemote(self, path, options):
        assert path == self.path
        self.opened += 1
        with socket.socket(socket.AF_UNIX) as connection:
            connection.connect(str(self.remote))
            return dbus.types.UnixFd(connection.fileno())
