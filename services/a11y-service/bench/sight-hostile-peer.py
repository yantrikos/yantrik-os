#!/usr/bin/env python3
"""A small hostile peer on the accessibility bus, for `sight-bench.py --gate`.

usage: sight-hostile-peer.py <service pid> <seconds> [connections]

It opens `connections` connections to the accessibility bus and, for `seconds`, sends each of
them as many focus-changed signals as it can, from objects that never answer a question. That
spends the watcher's ration of questions (per connection, and in all) the way a program that
wants the model blind would.

Every signal is addressed to the service under test, found by its process id, and to nobody
else: a signal with a destination is delivered whatever the match rules say, so it is as good as
a broadcast, and no other listener on the person's bus (their screen reader) ever sees one. It
never sends if the service is not on the bus. It stops at SIGTERM or when its time is up.
"""
import signal
import sys
import time

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

PID, SECONDS = int(sys.argv[1]), float(sys.argv[2])
CONNECTIONS = int(sys.argv[3]) if len(sys.argv) > 3 else 8
stopped = []
signal.signal(signal.SIGTERM, lambda *_: stopped.append(1))


def bus_address():
    session = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    return session.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress", None, None, Gio.DBusCallFlags.NONE, 2000, None).unpack()[0]


def owner_pid(connection, name):
    try:
        reply = connection.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetConnectionUnixProcessID", GLib.Variant("(s)", (name,)), None, Gio.DBusCallFlags.NONE, 2000, None)
    except GLib.Error:
        return None
    return reply.unpack()[0]


def main():
    flags = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION
    address = bus_address()
    peers = [Gio.DBusConnection.new_for_address_sync(address, flags, None, None) for _ in range(CONNECTIONS)]
    names = peers[0].call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames", None, None, Gio.DBusCallFlags.NONE, 2000, None).unpack()[0]
    service = next((n for n in names if n.startswith(":") and owner_pid(peers[0], n) == PID), None)
    if service is None:
        print("the service under test is not on the accessibility bus; sending nothing", file=sys.stderr)
        return 2
    sent, until, n = 0, time.time() + SECONDS, 0
    while time.time() < until and not stopped:
        for peer in peers:
            for _ in range(20):
                n += 1
                body = GLib.Variant("(siiva{sv})", ("focused", 1, 0, GLib.Variant("i", 0), {}))
                peer.emit_signal(service, f"/org/a11y/atspi/accessible/{n}", "org.a11y.atspi.Event.Object", "StateChanged", body)
                sent += 1
            peer.flush_sync(None)
        time.sleep(0.01)
    for peer in peers:
        peer.close_sync(None)
    print(f"sent {sent}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
